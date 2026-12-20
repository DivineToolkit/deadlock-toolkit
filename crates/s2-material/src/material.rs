//! Reading a material: the container, DATA as a checked `MaterialResourceData_t`, RERL and RED2.

use s2_kv3::{Document, Node, Strings, Val, Version, WireType};
use s2_resource::rerl::{self, ExtRef};
use s2_resource::{FourCC, Resource, ResourceBuf};

use crate::kind::{Kind, Param, Value, ValueType};
use crate::{Error, Result};

/// The largest file [`Material::parse`] reads; game materials are at most 7,676 bytes.
pub const MAX_BYTES: usize = 1 << 24;

/// Bounds for reading; build with [`Limits::new`] or `Limits::default()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// The largest file read.
    pub max_bytes: usize,
}

impl Limits {
    pub const fn new(max_bytes: usize) -> Self {
        Limits { max_bytes }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Limits::new(MAX_BYTES)
    }
}

pub(crate) const NAME: &str = "m_materialName";
pub(crate) const SHADER: &str = "m_shaderName";
pub(crate) const RENDER_ATTRIBUTES: &str = "m_renderAttributesUsed";
pub(crate) const CHILDREN: &str = "m_ChildResourceList";

/// A compiled material read in place: the container, DATA decoded and checked, RERL and RED2 decoded.
#[derive(Debug, Clone)]
pub struct Material<'a> {
    pub(crate) resource: Resource<'a>,
    pub(crate) data: Document,
    pub(crate) data_edited: bool,
    pub(crate) red2: Option<Document>,
    pub(crate) red2_edited: bool,
    /// RERL entries; `None` when the file has no RERL block.
    pub(crate) refs: Option<Vec<ExtRef>>,
    pub(crate) refs_edited: bool,
}

impl<'a> Material<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        Self::parse_with(bytes, Limits::default())
    }

    /// Reads the container, decodes DATA (and RED2, RERL) and checks DATA's layout.
    pub fn parse_with(bytes: &'a [u8], limits: Limits) -> Result<Self> {
        if bytes.len() > limits.max_bytes {
            return Err(Error::TooLarge { len: bytes.len(), max: limits.max_bytes });
        }
        let resource = Resource::parse(bytes)?;
        for (index, b) in resource.blocks().iter().enumerate() {
            if b.offset.is_none() {
                return Err(Error::NullBlock { index });
            }
        }
        let (_, data) = resource.find(FourCC::DATA).ok_or(Error::MissingBlock("DATA"))?;
        let data = s2_kv3::decode(data).map_err(|source| Error::Kv3 { block: "DATA", source })?;
        check(&data)?;
        let red2 = match resource.find(FourCC::RED2) {
            Some((_, b)) => Some(s2_kv3::decode(b).map_err(|source| Error::Kv3 { block: "RED2", source })?),
            None => None,
        };
        let refs = match resource.find(FourCC::RERL) {
            Some((_, b)) => Some(rerl::read(b)?),
            None => None,
        };
        Ok(Material { resource, data, data_edited: false, red2, red2_edited: false, refs, refs_edited: false })
    }

    /// The container as read.
    pub fn resource(&self) -> &Resource<'a> {
        &self.resource
    }

    /// DATA, with any edits.
    pub fn data(&self) -> &Document {
        &self.data
    }

    /// RED2 (the compiler's dependency record, not read by the engine), with any edits.
    pub fn red2(&self) -> Option<&Document> {
        self.red2.as_ref()
    }

    /// The KV3 version of DATA (v4 in old dev and tool materials, v5 elsewhere).
    pub fn version(&self) -> Version {
        self.data.header.version
    }

    /// `m_materialName`: the file's own path without `_c` in every game file.
    pub fn name(&self) -> &str {
        root_str(&self.data, NAME).unwrap_or_default()
    }

    /// `m_shaderName`, such as `pbr.vfx`.
    pub fn shader(&self) -> &str {
        root_str(&self.data, SHADER).unwrap_or_default()
    }

    /// Whether DATA has the list at all (every game file has all eleven).
    pub fn has_list(&self, kind: Kind) -> bool {
        member(&self.data.root, kind.member()).is_some()
    }

    /// The items of a list in stored order, duplicates included.
    pub fn params(&self, kind: Kind) -> impl Iterator<Item = Param<'_>> + '_ {
        list_items(&self.data.root, kind).filter_map(move |item| param(item, kind))
    }

    pub fn len(&self, kind: Kind) -> usize {
        list_items(&self.data.root, kind).count()
    }

    /// The first item of that name, ASCII case ignored, as the engine looks names up.
    pub fn get(&self, kind: Kind, name: &str) -> Option<Value<'_>> {
        self.params(kind).find(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.value)
    }

    /// `(slot, path)` of every texture param.
    pub fn textures(&self) -> impl Iterator<Item = (&str, &str)> + '_ {
        self.params(Kind::Texture).filter_map(|p| match p.value {
            Value::Texture(t) => Some((p.name, t)),
            _ => None,
        })
    }

    /// `m_renderAttributesUsed`, in stored order.
    pub fn render_attributes(&self) -> Vec<&str> {
        let Some(n) = member(&self.data.root, RENDER_ATTRIBUTES) else { return Vec::new() };
        strings_of(n)
    }

    /// The RERL entries; `None` when the file has none.
    pub fn references(&self) -> Option<&[ExtRef]> {
        self.refs.as_deref()
    }

    /// RED2 `m_ChildResourceList`, in stored order.
    pub fn child_resources(&self) -> Vec<&str> {
        self.red2.as_ref().and_then(|d| member(&d.root, CHILDREN)).map(strings_of).unwrap_or_default()
    }

    /// The file: every block in its place; DATA and RED2 encoded from the model (an edited one with the compiler's
    /// string table), RERL rewritten after a texture edit, every other block as read.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut buf = ResourceBuf::new(self.resource.version());
        let blocks = self.resource.blocks();
        let mut rerl_done = false;
        if self.refs_edited && self.resource.find(FourCC::RERL).is_none() {
            if let Some(refs) = self.refs.as_ref().filter(|r| !r.is_empty()) {
                buf.push(FourCC::RERL, rerl::write(refs))?;
            }
            rerl_done = true;
        }
        let (mut data_done, mut red2_done) = (false, false);
        for (index, info) in blocks.iter().enumerate() {
            let bytes = self.resource.block(index).ok_or(Error::NullBlock { index })?;
            match info.kind {
                FourCC::DATA if !data_done => {
                    data_done = true;
                    buf.push(FourCC::DATA, encode(&self.data, self.data_edited, "DATA")?)?;
                }
                FourCC::RED2 if !red2_done => {
                    red2_done = true;
                    match &self.red2 {
                        Some(d) => buf.push(FourCC::RED2, encode(d, self.red2_edited, "RED2")?)?,
                        None => buf.push(FourCC::RED2, bytes)?,
                    };
                }
                FourCC::RERL if !rerl_done => {
                    rerl_done = true;
                    match (&self.refs, self.refs_edited) {
                        (Some(refs), true) if refs.is_empty() => {}
                        (Some(refs), true) => {
                            buf.push(FourCC::RERL, rerl::write(refs))?;
                        }
                        _ => {
                            buf.push(FourCC::RERL, bytes)?;
                        }
                    }
                }
                kind => {
                    buf.push(kind, bytes)?;
                }
            }
        }
        buf.set_tail(self.resource.trailing());
        Ok(buf.encode())
    }
}

// An edited document gets a fresh string table, which the encoder fills in the saver's order.
fn encode(doc: &Document, edited: bool, block: &'static str) -> Result<Vec<u8>> {
    let out = if edited { Document { header: doc.header, strings: Strings::new(), root: doc.root.clone() }.encode() } else { doc.encode() };
    out.map_err(|source| Error::Kv3 { block, source })
}

pub(crate) fn member<'n>(root: &'n Node, key: &str) -> Option<&'n Node> {
    match &root.value {
        Val::Object(m) => m.iter().find(|(k, _)| k == key).map(|(_, n)| n),
        _ => None,
    }
}

pub(crate) fn member_mut<'n>(root: &'n mut Node, key: &str) -> Option<&'n mut Node> {
    match &mut root.value {
        Val::Object(m) => m.iter_mut().find(|(k, _)| k == key).map(|(_, n)| n),
        _ => None,
    }
}

fn root_str<'d>(doc: &'d Document, key: &str) -> Option<&'d str> {
    match &member(&doc.root, key)?.value {
        Val::String(s) => Some(s),
        _ => None,
    }
}

fn strings_of(n: &Node) -> Vec<&str> {
    fn one(ty: WireType, v: &Val) -> Option<&str> {
        if ty == WireType::String {
            as_str(v)
        } else {
            None
        }
    }
    match &n.value {
        Val::Typed(t) => t.items.iter().filter_map(|v| one(t.elem, v)).collect(),
        Val::Array(a) => a.iter().filter_map(|n| one(n.ty, &n.value)).collect(),
        _ => Vec::new(),
    }
}

fn as_str(v: &Val) -> Option<&str> {
    match v {
        Val::String(s) => Some(s),
        _ => None,
    }
}

/// The item objects of a list: a typed array of objects, or a plain array of object nodes.
pub(crate) fn list_items<'n>(root: &'n Node, kind: Kind) -> Box<dyn Iterator<Item = &'n [(String, Node)]> + 'n> {
    let obj = |v: &'n Val| match v {
        Val::Object(m) => Some(m.as_slice()),
        _ => None,
    };
    match member(root, kind.member()).map(|n| &n.value) {
        Some(Val::Typed(t)) if t.elem == WireType::Object => Box::new(t.items.iter().filter_map(obj)),
        Some(Val::Array(a)) => Box::new(a.iter().filter(|n| n.ty == WireType::Object).filter_map(move |n| obj(&n.value))),
        _ => Box::new(std::iter::empty()),
    }
}

pub(crate) fn item_name(item: &[(String, Node)]) -> Option<&str> {
    item.iter().find(|(k, _)| k == "m_name").and_then(|(_, n)| if n.ty == WireType::String { as_str(&n.value) } else { None })
}

fn param(item: &[(String, Node)], kind: Kind) -> Option<Param<'_>> {
    let name = item_name(item)?;
    let (_, node) = item.iter().find(|(k, _)| k == kind.value_key())?;
    Some(Param { name, value: value_of(node, kind.value_type())? })
}

fn real(ty: WireType, v: &Val) -> Option<f64> {
    match (ty, v) {
        (WireType::DoubleZero, _) => Some(0.0),
        (WireType::DoubleOne, _) => Some(1.0),
        (WireType::Double, Val::Double(d)) => Some(*d),
        (WireType::Float, Val::Float(f)) => Some(f64::from(*f)),
        _ => None,
    }
}

fn int(ty: WireType, v: &Val) -> Option<i32> {
    use WireType as T;
    let wide = match (ty, v) {
        (T::Int64Zero | T::UInt32Zero, _) => 0,
        (T::Int64One | T::UInt32One, _) => 1,
        (T::Int8 | T::Int16 | T::Int32 | T::Int64, Val::Int(i)) => *i,
        (T::UInt8 | T::UInt16 | T::UInt32 | T::UInt64, Val::UInt(u)) => i64::try_from(*u).ok()?,
        _ => return None,
    };
    i32::try_from(wide).ok()
}

fn vector(n: &Node) -> Option<[f32; 4]> {
    let lanes: Vec<f64> = match &n.value {
        Val::Typed(t) => t.items.iter().map(|v| real(t.elem, v)).collect::<Option<_>>()?,
        Val::Array(a) => a.iter().map(|n| real(n.ty, &n.value)).collect::<Option<_>>()?,
        _ => return None,
    };
    match lanes.as_slice() {
        [a, b, c, d] => Some([*a as f32, *b as f32, *c as f32, *d as f32]),
        _ => None,
    }
}

fn value_of(n: &Node, ty: ValueType) -> Option<Value<'_>> {
    Some(match ty {
        ValueType::Int => Value::Int(int(n.ty, &n.value)?),
        ValueType::Float => Value::Float(real(n.ty, &n.value)? as f32),
        ValueType::Vector => Value::Vector(vector(n)?),
        ValueType::Texture if n.ty == WireType::String => Value::Texture(as_str(&n.value)?),
        ValueType::String if n.ty == WireType::String => Value::String(as_str(&n.value)?),
        ValueType::Expression if n.ty == WireType::Blob => match &n.value {
            Val::Blob(b) => Value::Expression(b),
            _ => return None,
        },
        _ => return None,
    })
}

fn shape(at: impl Into<String>, reason: &'static str) -> Error {
    Error::Shape { at: at.into(), reason }
}

/// DATA must be an object whose name and shader are strings and whose lists hold items the view can read.
fn check(doc: &Document) -> Result<()> {
    let Val::Object(_) = &doc.root.value else { return Err(shape("root", "not an object")) };
    for key in [NAME, SHADER] {
        if root_str(doc, key).is_none() {
            return Err(shape(key, "missing or not a string"));
        }
    }
    for kind in Kind::ALL {
        let Some(list) = member(&doc.root, kind.member()) else { continue };
        let at = |i: usize| format!("{}[{i}]", kind.member());
        let count = match &list.value {
            Val::Typed(t) if t.elem == WireType::Object => t.items.len(),
            Val::Array(a) if a.iter().all(|n| n.ty == WireType::Object) => a.len(),
            _ => return Err(shape(kind.member(), "not an array of objects")),
        };
        if list_items(&doc.root, kind).count() != count {
            return Err(shape(kind.member(), "not an array of objects"));
        }
        for (i, item) in list_items(&doc.root, kind).enumerate() {
            if item_name(item).is_none() {
                return Err(shape(at(i), "no string m_name"));
            }
            if param(item, kind).is_none() {
                return Err(shape(at(i), "no value of the list's type"));
            }
        }
    }
    if let Some(n) = member(&doc.root, RENDER_ATTRIBUTES) {
        let ok = match &n.value {
            Val::Typed(t) => t.elem == WireType::String,
            Val::Array(a) => a.iter().all(|n| n.ty == WireType::String),
            _ => false,
        };
        if !ok {
            return Err(shape(RENDER_ATTRIBUTES, "not an array of strings"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{self, Mat};

    #[test]
    fn reads_every_list() {
        let bytes = Mat::sample().build();
        let m = Material::parse(&bytes).unwrap();
        assert_eq!(m.name(), "materials/test/sample.vmat");
        assert_eq!(m.shader(), "pbr.vfx");
        assert_eq!(m.get(Kind::Int, "f_alpha_test"), Some(Value::Int(1)));
        assert_eq!(m.get(Kind::Int, "g_nCount"), Some(Value::Int(-7)));
        assert_eq!(m.get(Kind::Float, "g_flAlphaTestReference1"), Some(Value::Float(0.25)));
        assert_eq!(m.get(Kind::Vector, "g_vColorTint1"), Some(Value::Vector([1.0, 0.5, 0.0, 0.0])));
        assert_eq!(m.textures().collect::<Vec<_>>(), [("g_tColor", "materials/test/a.vtex"), ("g_tNormal", "materials/test/b.vtex")]);
        assert_eq!(m.get(Kind::Dynamic, "g_flSelfIllumScale1"), Some(Value::Expression(&[0x19, 1, 2, 3, 4, 0])));
        assert_eq!(m.get(Kind::StringAttribute, "PhysicsSurfaceProperties"), Some(Value::String("metal")));
        assert_eq!(m.get(Kind::IntAttribute, "RepresentativeTextureWidth"), Some(Value::Int(512)));
        assert_eq!(m.render_attributes(), ["$SELFILLUM"]);
        assert_eq!(m.len(Kind::TextureAttribute), 0);
        assert!(m.has_list(Kind::TextureAttribute));
        let names: Vec<_> = m.references().unwrap().iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["materials/test/a.vtex", "materials/test/b.vtex"]);
        assert_eq!(m.child_resources(), ["materials/test/a.vtex", "materials/test/b.vtex"]);
    }

    #[test]
    fn untouched_writes_the_same_bytes() {
        for version in [Version::V4, Version::V5] {
            let bytes = Mat { version, ..Mat::sample() }.build();
            assert_eq!(Material::parse(&bytes).unwrap().to_bytes().unwrap(), bytes);
        }
        let bare = Mat { textures: vec![], ..Mat::sample() }.build();
        let m = Material::parse(&bare).unwrap();
        assert!(m.references().is_none());
        assert_eq!(m.to_bytes().unwrap(), bare);
    }

    #[test]
    fn data_must_be_a_material() {
        let not_object = testutil::with_data(&testutil::doc(s2_kv3::Value::Array(vec![]), Version::V5));
        assert!(matches!(Material::parse(&not_object), Err(Error::Shape { .. })));
        let mut v = Mat::sample().data_value();
        if let s2_kv3::Value::Object(m) = &mut v {
            m.retain(|(k, _)| k != SHADER);
        }
        let no_shader = testutil::with_data(&testutil::doc(v, Version::V5));
        assert!(matches!(Material::parse(&no_shader), Err(Error::Shape { reason: "missing or not a string", .. })));
        let mut v = Mat::sample().data_value();
        testutil::set_member(
            &mut v,
            "m_floatParams",
            s2_kv3::Value::Array(vec![s2_kv3::Value::Object(vec![("m_name".into(), s2_kv3::Value::String("x".into()))])]),
        );
        let no_value = testutil::with_data(&testutil::doc(v, Version::V5));
        assert!(matches!(Material::parse(&no_value), Err(Error::Shape { reason: "no value of the list's type", .. })));
        let mut v = Mat::sample().data_value();
        testutil::set_member(&mut v, "m_textureParams", s2_kv3::Value::Int(3));
        assert!(matches!(Material::parse(&testutil::with_data(&testutil::doc(v, Version::V5))), Err(Error::Shape { .. })));
    }

    #[test]
    fn missing_data_and_size_limit() {
        let mut buf = ResourceBuf::new(1);
        buf.push(FourCC::RED2, testutil::doc(s2_kv3::Value::Object(vec![]), Version::V5).encode().unwrap()).unwrap();
        assert!(matches!(Material::parse(&buf.encode()), Err(Error::MissingBlock("DATA"))));
        let bytes = Mat::sample().build();
        assert!(matches!(Material::parse_with(&bytes, Limits::new(10)), Err(Error::TooLarge { max: 10, .. })));
        assert!(Material::parse(&bytes[..bytes.len() - 1]).is_err());
    }
}
