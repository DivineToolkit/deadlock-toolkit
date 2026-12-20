//! Edits: values written as the compiler writes them, items kept in its order, references kept in step.

use std::collections::BTreeSet;

use s2_kv3::{Flag, Node, Typed, Val, Value as Kv, Version, WireType};
use s2_resource::rerl::ExtRef;

use crate::kind::{name_order, Kind, Value, ValueType};
use crate::material::{item_name, list_items, member, member_mut, Material, CHILDREN, NAME, RENDER_ATTRIBUTES, SHADER};
use crate::{Error, Result};

/// The most items a list may hold; the game's largest has 120.
pub const MAX_ITEMS: usize = 4096;

/// The longest expression the engine keeps whole: it stores the length as a u16.
pub const MAX_EXPRESSION: usize = u16::MAX as usize;

/// Whether the RED2 child list names a texture. The compiler lists every texture it built from images for the
/// material and never a standalone texture compiled from its own `.vtex` source. The engine does not read the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureOrigin {
    /// Built for this material: listed once per slot.
    Compiled,
    /// A texture of its own (`.vtex` source): not listed.
    Standalone,
}

/// A `.vtex` reference as DATA and RERL store it: lowercase, `/`, without `_c`, relative to the game folder.
pub fn texture_ref(path: &str) -> Result<String> {
    let bad = |reason| Error::TexturePath { path: path.to_owned(), reason };
    if path.contains('\0') {
        return Err(bad("it has a NUL byte"));
    }
    let name = ExtRef::named(path).name;
    if name.starts_with('/') || name.contains(':') {
        return Err(bad("it is not relative to the game folder"));
    }
    if name.split('/').any(|p| p == "..") {
        return Err(bad("it climbs out with .."));
    }
    if name.ends_with(".vtex_c") {
        return Err(bad("it names the compiled file; drop the _c"));
    }
    if !name.ends_with(".vtex") || name.len() == ".vtex".len() || name.ends_with("/.vtex") {
        return Err(bad("it is not a .vtex path"));
    }
    Ok(name)
}

/// The value node as the compiler writes it: 0 and 1 as constants, other ints as int32, floats as f32-exact doubles,
/// vectors as four doubles in a typed array, texture paths with the resource flag.
pub(crate) fn value_node(name: &str, v: Value<'_>, version: Version) -> Result<Node> {
    let finite = |f: f32| if f.is_finite() { Ok(f64::from(f)) } else { Err(Error::NotFinite { name: name.to_owned(), value: f }) };
    let kv = match v {
        Value::Int(i) => Kv::Int(i.into()),
        Value::Float(f) => Kv::Double(finite(f)?),
        Value::Vector(l) => Kv::Array(l.iter().map(|&f| finite(f).map(Kv::Double)).collect::<Result<_>>()?),
        Value::Texture(t) => return Ok(Node { ty: WireType::String, flag: Some(Flag::Resource), value: Val::String(texture_ref(t)?) }),
        Value::Expression(b) if b.len() > MAX_EXPRESSION => return Err(Error::ExpressionTooLong { name: name.to_owned(), len: b.len() }),
        Value::Expression(b) => Kv::Blob(b.to_vec()),
        Value::String(s) if s.contains('\0') => return Err(Error::Nul),
        Value::String(s) => Kv::String(s.to_owned()),
    };
    Node::from_value(&kv, version).map_err(|source| Error::Kv3 { block: "DATA", source })
}

fn check_type(kind: Kind, v: &Value<'_>) -> Result<()> {
    if kind.value_type() == v.value_type() {
        Ok(())
    } else {
        Err(Error::WrongType { kind, want: kind.value_type(), got: v.value_type() })
    }
}

fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.contains('\0') {
        return Err(Error::BadName(name.to_owned()));
    }
    Ok(())
}

/// The item objects of a list, mutable; plain arrays of objects too.
fn items_mut(list: &mut Node) -> Vec<&mut Vec<(String, Node)>> {
    match &mut list.value {
        Val::Typed(t) if t.elem == WireType::Object => t
            .items
            .iter_mut()
            .filter_map(|v| match v {
                Val::Object(m) => Some(m),
                _ => None,
            })
            .collect(),
        Val::Array(a) => a
            .iter_mut()
            .filter_map(|n| match &mut n.value {
                Val::Object(m) => Some(m),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The saver's array node for a list of `len` objects.
fn reshape(list: &mut Node) {
    let len = match &list.value {
        Val::Typed(t) => t.items.len(),
        Val::Array(a) => a.len(),
        _ => return,
    };
    if len == 0 {
        *list = Node::new(WireType::Array, Val::Array(Vec::new()));
        return;
    }
    if let Val::Typed(_) = &list.value {
        list.ty = if len > 255 { WireType::ArrayTyped } else { WireType::ArrayTypedByteLength };
    }
}

impl Material<'_> {
    /// Sets every item of that name (ASCII case ignored) to `value`; returns how many. A texture param is a repoint
    /// ([`Material::set_texture`]).
    pub fn set(&mut self, kind: Kind, name: &str, value: Value<'_>) -> Result<usize> {
        check_type(kind, &value)?;
        if kind == Kind::Texture {
            let Value::Texture(path) = value else { return Err(Error::WrongType { kind, want: ValueType::Texture, got: value.value_type() }) };
            return self.set_texture(name, path);
        }
        let node = value_node(name, value, self.version())?;
        self.replace_values(kind, name, &node).map(|(n, _)| n)
    }

    pub fn set_int(&mut self, name: &str, v: i32) -> Result<usize> {
        self.set(Kind::Int, name, Value::Int(v))
    }

    pub fn set_float(&mut self, name: &str, v: f32) -> Result<usize> {
        self.set(Kind::Float, name, Value::Float(v))
    }

    pub fn set_vector(&mut self, name: &str, v: [f32; 4]) -> Result<usize> {
        self.set(Kind::Vector, name, Value::Vector(v))
    }

    /// Points a texture slot at another `.vtex` and keeps RERL and RED2's child list in step; returns how many items
    /// changed. The path is stored lowercase with `/` and without `_c`, as the compiler stores it. The new texture
    /// takes the old one's [`TextureOrigin`]: listed in the child list if the old one was.
    pub fn set_texture(&mut self, name: &str, path: &str) -> Result<usize> {
        self.repoint(name, path, None)
    }

    /// [`Material::set_texture`] with the new texture's origin given: a compiled texture is listed in the child
    /// list, a standalone one is not.
    pub fn set_texture_as(&mut self, name: &str, path: &str, origin: TextureOrigin) -> Result<usize> {
        self.repoint(name, path, Some(origin))
    }

    fn repoint(&mut self, name: &str, path: &str, origin: Option<TextureOrigin>) -> Result<usize> {
        let node = value_node(name, Value::Texture(path), self.version())?;
        let new = match &node.value {
            Val::String(s) => s.clone(),
            _ => return Err(Error::TexturePath { path: path.to_owned(), reason: "it is not a .vtex path" }),
        };
        let (n, old) = self.replace_values(Kind::Texture, name, &node)?;
        if let Some(mut kids) = self.children() {
            for o in old {
                let listed = take_one(&mut kids, &o);
                let origin = origin.unwrap_or(if listed { TextureOrigin::Compiled } else { TextureOrigin::Standalone });
                if origin == TextureOrigin::Compiled {
                    kids.push(new.clone());
                }
            }
            self.set_children(kids);
        }
        self.sync_refs();
        Ok(n)
    }

    /// Sets `m_shaderName` to a `.vfx` file name without folders (anything else loads `error.vfx`). The engine
    /// ignores params the new shader does not declare and clamps values to its ranges; features, texture packings
    /// and expressions are not checked here.
    pub fn set_shader(&mut self, shader: &str) -> Result<()> {
        if crate::shader_stem(shader).is_none() {
            return Err(Error::BadShader(shader.to_owned()));
        }
        self.set_root_str(SHADER, shader)
    }

    /// [`Material::set_shader`] for a shader that must resolve in `vpks` (searched as [`ShaderInfo::load`]
    /// does); returns what the shader declares.
    ///
    /// [`ShaderInfo::load`]: crate::shader::ShaderInfo::load
    #[cfg(feature = "shader")]
    pub fn set_shader_checked(&mut self, vpks: &[&s2_vpk::VpkArchive], shader: &str) -> Result<crate::shader::ShaderInfo> {
        if crate::shader_stem(shader).is_none() {
            return Err(Error::BadShader(shader.to_owned()));
        }
        let info = crate::shader::ShaderInfo::load(vpks, shader)?;
        self.set_root_str(SHADER, shader)?;
        Ok(info)
    }

    /// Sets `m_materialName` (the file's own path without `_c` in every game file; only logs read it).
    pub fn set_name(&mut self, path: &str) -> Result<()> {
        self.set_root_str(NAME, path)
    }

    fn set_root_str(&mut self, key: &str, v: &str) -> Result<()> {
        if v.contains('\0') {
            return Err(Error::Nul);
        }
        let slot = member_mut(&mut self.data.root, key).ok_or(Error::Shape { at: key.to_owned(), reason: "missing or not a string" })?;
        slot.value = Val::String(v.to_owned());
        self.data_edited = true;
        Ok(())
    }

    /// Adds an item at the compiler's place in [`name_order`]. A texture param counts as
    /// [`TextureOrigin::Compiled`] (see [`Material::insert_texture`]).
    pub fn insert(&mut self, kind: Kind, name: &str, value: Value<'_>) -> Result<()> {
        self.insert_as(kind, name, value, TextureOrigin::Compiled)
    }

    /// Adds a texture param whose texture has the given origin.
    pub fn insert_texture(&mut self, name: &str, path: &str, origin: TextureOrigin) -> Result<()> {
        self.insert_as(Kind::Texture, name, Value::Texture(path), origin)
    }

    fn insert_as(&mut self, kind: Kind, name: &str, value: Value<'_>, origin: TextureOrigin) -> Result<()> {
        check_name(name)?;
        check_type(kind, &value)?;
        let node = value_node(name, value, self.version())?;
        let names: Vec<&str> = list_items(&self.data.root, kind).filter_map(item_name).collect();
        if !self.has_list(kind) {
            return Err(Error::NoList(kind));
        }
        if names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            return Err(Error::Exists { kind, name: name.to_owned() });
        }
        if names.len() >= MAX_ITEMS {
            return Err(Error::TooMany { kind, max: MAX_ITEMS });
        }
        let at = names.iter().position(|n| name_order(n, name).is_gt()).unwrap_or(names.len());
        let texture = match &node.value {
            Val::String(s) if kind == Kind::Texture => Some(s.clone()),
            _ => None,
        };
        let item = vec![("m_name".to_owned(), Node::new(WireType::String, Val::String(name.to_owned()))), (kind.value_key().to_owned(), node)];
        let list = member_mut(&mut self.data.root, kind.member()).ok_or(Error::NoList(kind))?;
        if matches!(&list.value, Val::Array(a) if a.is_empty()) {
            *list = Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Object, flag: None, items: Vec::new() }));
        }
        // Positions count object items only; a plain array holds nothing else after the shape check.
        match &mut list.value {
            Val::Typed(t) => t.items.insert(at, Val::Object(item)),
            Val::Array(a) => a.insert(at, Node::new(WireType::Object, Val::Object(item))),
            _ => return Err(Error::NoList(kind)),
        }
        reshape(list);
        self.data_edited = true;
        if let Some(t) = texture {
            if let (Some(mut kids), TextureOrigin::Compiled) = (self.children(), origin) {
                kids.push(t);
                self.set_children(kids);
            }
            self.sync_refs();
        }
        Ok(())
    }

    /// Removes every item of that name, ASCII case ignored; returns how many. A list left empty becomes the plain empty
    /// array the compiler writes. A param the shader declares then takes the shader's default.
    pub fn remove(&mut self, kind: Kind, name: &str) -> Result<usize> {
        let list = member_mut(&mut self.data.root, kind.member()).ok_or(Error::NoList(kind))?;
        let hit = |m: &[(String, Node)]| item_name(m).is_some_and(|n| n.eq_ignore_ascii_case(name));
        let mut gone: Vec<String> = Vec::new();
        let texture = |m: &[(String, Node)]| {
            m.iter().find(|(k, _)| k == "m_pValue").and_then(|(_, n)| match &n.value {
                Val::String(s) => Some(s.clone()),
                _ => None,
            })
        };
        let before = match &mut list.value {
            Val::Typed(t) => {
                let before = t.items.len();
                t.items.retain(|v| match v {
                    Val::Object(m) if hit(m) => {
                        gone.extend(texture(m));
                        false
                    }
                    _ => true,
                });
                before - t.items.len()
            }
            Val::Array(a) => {
                let before = a.len();
                a.retain(|n| match &n.value {
                    Val::Object(m) if hit(m) => {
                        gone.extend(texture(m));
                        false
                    }
                    _ => true,
                });
                before - a.len()
            }
            _ => 0,
        };
        if before == 0 {
            return Err(Error::NotFound { kind, name: name.to_owned() });
        }
        reshape(list);
        self.data_edited = true;
        if kind == Kind::Texture {
            if let Some(mut kids) = self.children() {
                for t in gone {
                    take_one(&mut kids, &t);
                }
                self.set_children(kids);
            }
            self.sync_refs();
        }
        Ok(before)
    }

    /// Puts `node` as the value of every item named `name`; returns the count and the old string values.
    fn replace_values(&mut self, kind: Kind, name: &str, node: &Node) -> Result<(usize, Vec<String>)> {
        let list = member_mut(&mut self.data.root, kind.member()).ok_or(Error::NoList(kind))?;
        let (mut n, mut old) = (0, Vec::new());
        for item in items_mut(list) {
            if !item_name(item).is_some_and(|x| x.eq_ignore_ascii_case(name)) {
                continue;
            }
            if let Some((_, slot)) = item.iter_mut().find(|(k, _)| k == kind.value_key()) {
                if let Val::String(s) = &slot.value {
                    old.push(s.clone());
                }
                *slot = node.clone();
                n += 1;
            }
        }
        if n == 0 {
            return Err(Error::NotFound { kind, name: name.to_owned() });
        }
        self.data_edited = true;
        Ok((n, old))
    }

    /// RERL: the sorted, de-duplicated texture params, as in every game file.
    fn sync_refs(&mut self) {
        let set: BTreeSet<String> = self.textures().map(|(_, t)| ExtRef::named(t).name).collect();
        let refs: Vec<ExtRef> = set.iter().map(|t| ExtRef::named(t)).collect();
        if self.refs.as_deref() != Some(refs.as_slice()) && !(self.refs.is_none() && refs.is_empty()) {
            self.refs = Some(refs);
            self.refs_edited = true;
        }
    }

    /// RED2's child list as strings; `None` when there is no RED2 or no list of strings.
    fn children(&self) -> Option<Vec<String>> {
        let list = member(&self.red2.as_ref()?.root, CHILDREN)?;
        let s = |v: &Val| if let Val::String(s) = v { Some(s.clone()) } else { None };
        match &list.value {
            Val::Typed(t) if t.elem == WireType::String => Some(t.items.iter().filter_map(s).collect()),
            Val::Array(a) if a.iter().all(|n| n.ty == WireType::String) => Some(a.iter().filter_map(|n| s(&n.value)).collect()),
            _ => None,
        }
    }

    /// Stores the child list byte-sorted, as every game file has it; an unchanged list keeps its node.
    fn set_children(&mut self, mut kids: Vec<String>) {
        kids.sort();
        if self.children().as_ref() == Some(&kids) {
            return;
        }
        let Some(red2) = self.red2.as_mut() else { return };
        let Ok(node) = Node::from_value(&Kv::Array(kids.into_iter().map(Kv::String).collect()), red2.header.version) else { return };
        if let Some(slot) = member_mut(&mut red2.root, CHILDREN) {
            *slot = node;
            self.red2_edited = true;
        }
    }

    /// The attribute hashes the material's expressions read (`19`, `1F`), each once, in list order; blobs that do
    /// not decode are skipped.
    pub fn expression_attributes(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for kind in [Kind::Dynamic, Kind::DynamicTexture] {
            for p in self.params(kind) {
                let Value::Expression(b) = p.value else { continue };
                for h in crate::expr::Expr::decode(b).map(|e| e.attributes()).unwrap_or_default() {
                    if !out.contains(&h) {
                        out.push(h);
                    }
                }
            }
        }
        out
    }

    /// Makes `m_renderAttributesUsed` the set of attributes the expressions read, as every game file has it: names no
    /// expression reads leave, and a read attribute not yet listed is appended under its name from `names` (or from
    /// the list itself). Returns the hashes no name was found for. The game's own order within the list follows no
    /// rule found yet, so existing entries keep theirs.
    pub fn sync_render_attributes(&mut self, names: &[&str]) -> Result<Vec<u32>> {
        let read = self.expression_attributes();
        let old: Vec<String> = self.render_attributes().iter().map(|s| (*s).to_owned()).collect();
        let hash = |n: &str| crate::expr::attribute_hash(n);
        let mut list: Vec<String> = old.iter().filter(|n| read.contains(&hash(n))).cloned().collect();
        let mut unnamed = Vec::new();
        for h in read {
            if list.iter().any(|n| hash(n) == h) {
                continue;
            }
            match names.iter().find(|n| hash(n) == h) {
                Some(n) if !n.contains('\0') => list.push((*n).to_owned()),
                _ => unnamed.push(h),
            }
        }
        if list != old {
            let version = self.version();
            let node =
                Node::from_value(&Kv::Array(list.into_iter().map(Kv::String).collect()), version).map_err(|source| Error::Kv3 { block: "DATA", source })?;
            let slot = member_mut(&mut self.data.root, RENDER_ATTRIBUTES).ok_or(Error::Shape { at: RENDER_ATTRIBUTES.to_owned(), reason: "missing" })?;
            *slot = node;
            self.data_edited = true;
        }
        Ok(unnamed)
    }
}

// Removes one occurrence; whether there was one.
fn take_one(kids: &mut Vec<String>, t: &str) -> bool {
    match kids.iter().position(|k| k == t) {
        Some(i) => {
            kids.remove(i);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{value_type_of, Mat};

    fn sample() -> Vec<u8> {
        Mat::sample().build()
    }

    #[test]
    fn values_use_the_compiler_codes() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        m.set_int("g_nCount", 0).unwrap();
        m.set_int("F_ALPHA_TEST", 5).unwrap();
        m.set_float("g_flSelfIllumScale1", 0.1).unwrap();
        m.set_float("TextureBias", 1.0).unwrap();
        m.set_vector("g_vColorTint1", [0.0, 0.0, 0.0, 0.0]).unwrap();
        let d = m.data();
        assert_eq!(value_type_of(d, "m_intParams", "g_nCount", "m_nValue"), Some(WireType::Int64Zero));
        assert_eq!(value_type_of(d, "m_intParams", "F_ALPHA_TEST", "m_nValue"), Some(WireType::Int32));
        assert_eq!(value_type_of(d, "m_floatParams", "TextureBias", "m_flValue"), Some(WireType::DoubleOne));
        assert_eq!(value_type_of(d, "m_vectorParams", "g_vColorTint1", "m_value"), Some(WireType::ArrayTypedAux));
        assert_eq!(m.get(Kind::Float, "g_flSelfIllumScale1"), Some(Value::Float(0.1)));
        // The double is the f32 widened, as the game stores floats.
        let v = m.data().root.to_value();
        let f = v.get("m_floatParams").unwrap().as_array().unwrap()[1].get("m_flValue").unwrap().as_f64().unwrap();
        assert_eq!(f, f64::from(0.1f32));
        let again = Material::parse(&m.to_bytes().unwrap()).unwrap().to_bytes().unwrap();
        assert_eq!(again, m.to_bytes().unwrap());
    }

    #[test]
    fn v4_vectors_are_byte_length_arrays() {
        let bytes = Mat { version: Version::V4, ..Mat::sample() }.build();
        let mut m = Material::parse(&bytes).unwrap();
        m.set_vector("g_vColorTint1", [0.5, 0.5, 0.5, 1.0]).unwrap();
        assert_eq!(value_type_of(m.data(), "m_vectorParams", "g_vColorTint1", "m_value"), Some(WireType::ArrayTypedByteLength));
    }

    #[test]
    fn setting_a_value_to_itself_changes_no_byte() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        m.set_int("F_ALPHA_TEST", 1).unwrap();
        m.set_float("g_flAlphaTestReference1", 0.25).unwrap();
        m.set_vector("g_vColorTint1", [1.0, 0.5, 0.0, 0.0]).unwrap();
        m.set_texture("g_tColor", "materials/test/a.vtex").unwrap();
        m.set(Kind::StringAttribute, "PhysicsSurfaceProperties", Value::String("metal")).unwrap();
        m.set(Kind::Dynamic, "g_flSelfIllumScale1", Value::Expression(&[0x19, 1, 2, 3, 4, 0])).unwrap();
        assert_eq!(m.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn edits_refuse_what_the_list_cannot_hold() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        assert!(matches!(m.set_float("g_flNoSuch", 1.0), Err(Error::NotFound { kind: Kind::Float, .. })));
        assert!(matches!(m.set(Kind::Float, "TextureBias", Value::Int(1)), Err(Error::WrongType { .. })));
        assert!(matches!(m.set_float("TextureBias", f32::NAN), Err(Error::NotFinite { .. })));
        assert!(matches!(m.set_vector("g_vColorTint1", [0.0, f32::INFINITY, 0.0, 0.0]), Err(Error::NotFinite { .. })));
        assert!(matches!(m.insert(Kind::Float, "textureBIAS", Value::Float(2.0)), Err(Error::Exists { .. })));
        assert!(matches!(m.insert(Kind::Float, "", Value::Float(2.0)), Err(Error::BadName(_))));
        assert!(matches!(m.insert(Kind::Float, "a\0b", Value::Float(2.0)), Err(Error::BadName(_))));
        assert!(matches!(m.set(Kind::StringAttribute, "PhysicsSurfaceProperties", Value::String("a\0")), Err(Error::Nul)));
        assert!(matches!(m.set_texture("g_tColor", "materials/test/c.vtex_c"), Err(Error::TexturePath { .. })));
        assert!(matches!(m.set_texture("g_tColor", "materials/test/c.png"), Err(Error::TexturePath { .. })));
        assert!(matches!(m.set_texture("g_tColor", ".vtex"), Err(Error::TexturePath { .. })));
        assert!(matches!(m.remove(Kind::Vector, "g_vNoSuch"), Err(Error::NotFound { .. })));
        assert_eq!(m.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn names_match_without_case_as_the_engine_looks_them_up() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        assert_eq!(m.set_float("TEXTUREBIAS", 0.5).unwrap(), 1);
        assert_eq!(m.get(Kind::Float, "TextureBias"), Some(Value::Float(0.5)));
    }

    #[test]
    fn insert_goes_to_the_compiler_place() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        m.insert(Kind::Float, "g_flMetalness1", Value::Float(0.5)).unwrap();
        m.insert(Kind::Float, "a_first", Value::Float(1.0)).unwrap();
        m.insert(Kind::Float, "Zed", Value::Float(0.0)).unwrap();
        let names: Vec<_> = m.params(Kind::Float).map(|p| p.name).collect();
        assert_eq!(names, ["a_first", "g_flAlphaTestReference1", "g_flMetalness1", "g_flSelfIllumScale1", "TextureBias", "Zed"]);
        // `_` sorts before letters, as with lowercase folding.
        m.insert(Kind::Int, "F_ALPHA", Value::Int(1)).unwrap();
        m.insert(Kind::Int, "F_ALPHA_TESTX", Value::Int(1)).unwrap();
        let names: Vec<_> = m.params(Kind::Int).map(|p| p.name).collect();
        assert_eq!(names, ["F_ALPHA", "F_ALPHA_TEST", "F_ALPHA_TESTX", "F_SELF_ILLUM", "g_nCount"]);
    }

    #[test]
    fn remove_then_insert_gives_the_same_bytes() {
        let bytes = sample();
        let m0 = Material::parse(&bytes).unwrap();
        for kind in Kind::ALL {
            let items: Vec<(String, String)> = m0.params(kind).map(|p| (p.name.to_owned(), format!("{:?}", p.value))).collect();
            for (name, _) in items {
                let mut m = Material::parse(&bytes).unwrap();
                let value = m0.get(kind, &name).unwrap();
                assert_eq!(m.remove(kind, &name).unwrap(), 1);
                assert!(m.get(kind, &name).is_none());
                m.insert(kind, &name, value).unwrap();
                assert_eq!(m.to_bytes().unwrap(), bytes, "{kind} {name}");
            }
        }
    }

    #[test]
    fn emptied_lists_become_plain_arrays_and_fill_again() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        m.remove(Kind::Vector, "g_vColorTint1").unwrap();
        let list = member(&m.data().root, "m_vectorParams").unwrap();
        assert_eq!(list.ty, WireType::Array);
        m.insert(Kind::FloatAttribute, "SolarRadius", Value::Float(2.0)).unwrap();
        let list = member(&m.data().root, "m_floatAttributes").unwrap();
        assert_eq!(list.ty, WireType::ArrayTypedByteLength);
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        assert_eq!(back.get(Kind::FloatAttribute, "SolarRadius"), Some(Value::Float(2.0)));
        assert_eq!(back.len(Kind::Vector), 0);
    }

    #[test]
    fn a_repoint_keeps_rerl_and_children_in_step() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        assert_eq!(m.set_texture("g_tNormal", "Materials\\Test\\C.vtex").unwrap(), 1);
        assert_eq!(m.get(Kind::Texture, "g_tNormal"), Some(Value::Texture("materials/test/c.vtex")));
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        let names: Vec<_> = back.references().unwrap().iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["materials/test/a.vtex", "materials/test/c.vtex"]);
        assert_eq!(back.references().unwrap()[1], ExtRef::named("materials/test/c.vtex"));
        assert_eq!(back.child_resources(), ["materials/test/a.vtex", "materials/test/c.vtex"]);
        // Two slots on one texture: RERL once, the child list twice.
        let mut m = back.clone();
        m.set_texture("g_tNormal", "materials/test/a.vtex").unwrap();
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        assert_eq!(back.references().unwrap().len(), 1);
        assert_eq!(back.child_resources(), ["materials/test/a.vtex", "materials/test/a.vtex"]);
    }

    #[test]
    fn rerl_comes_and_goes_with_the_textures() {
        let bare = Mat { textures: vec![], ..Mat::sample() }.build();
        let mut m = Material::parse(&bare).unwrap();
        m.insert(Kind::Texture, "g_tColor", Value::Texture("materials/test/a.vtex")).unwrap();
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        assert_eq!(back.resource().blocks()[0].kind, s2_resource::FourCC::RERL);
        assert_eq!(back.references().unwrap(), [ExtRef::named("materials/test/a.vtex")]);
        assert_eq!(back.child_resources(), ["materials/test/a.vtex"]);
        let mut m = back.clone();
        m.remove(Kind::Texture, "g_tColor").unwrap();
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        assert!(back.references().is_none());
        assert_eq!(out, bare);
    }

    #[test]
    fn name_and_shader() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        m.set_shader("generic.vfx").unwrap();
        m.set_name("materials/test/other.vmat").unwrap();
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        assert_eq!((back.shader(), back.name()), ("generic.vfx", "materials/test/other.vmat"));
        for bad in ["a\0.vfx", "pbr", "shaders/pbr.vfx", "pbr.vmat", ""] {
            assert!(matches!(m.set_shader(bad), Err(Error::BadShader(_))), "{bad:?}");
        }
        assert_eq!(m.shader(), "generic.vfx");
    }

    #[test]
    fn texture_refs_are_normalised() {
        assert_eq!(texture_ref("Materials\\A//B.VTEX").unwrap(), "materials/a/b.vtex");
        assert!(texture_ref("a.vtex_c").is_err());
        assert!(texture_ref("a/.vtex").is_err());
        assert!(texture_ref("a\0.vtex").is_err());
        for outside in ["c:/x.vtex", "C:\\x.vtex", "../x.vtex", "materials/../../x.vtex", "/x.vtex", "\\x.vtex"] {
            assert!(texture_ref(outside).is_err(), "{outside}");
        }
        assert_eq!(texture_ref("materials/./x.vtex").unwrap(), "materials/x.vtex");
    }

    #[test]
    fn expressions_longer_than_the_engine_keeps_are_refused() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        let long = vec![1u8; MAX_EXPRESSION + 1];
        assert!(matches!(m.set(Kind::Dynamic, "g_flSelfIllumScale1", Value::Expression(&long)), Err(Error::ExpressionTooLong { .. })));
        assert!(matches!(m.insert(Kind::Dynamic, "g_flOther", Value::Expression(&long)), Err(Error::ExpressionTooLong { .. })));
        let mut ok = vec![1u8; MAX_EXPRESSION];
        ok[MAX_EXPRESSION - 1] = 0;
        m.set(Kind::Dynamic, "g_flSelfIllumScale1", Value::Expression(&ok)).unwrap();
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        assert_eq!(back.get(Kind::Dynamic, "g_flSelfIllumScale1"), Some(Value::Expression(&ok)));
    }

    #[test]
    fn render_attributes_follow_the_expressions() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        // The sample's expression reads a hash no name gives; the list holds $SELFILLUM, which it does not read.
        assert_eq!(m.expression_attributes(), [0x0403_0201]);
        assert_eq!(m.sync_render_attributes(&[]).unwrap(), [0x0403_0201]);
        assert!(m.render_attributes().is_empty());
        let code = crate::expr::Expr::from_ops([
            crate::expr::Op::Attribute(crate::expr::attribute_hash("$SELFILLUM")),
            crate::expr::Op::Attribute(crate::expr::attribute_hash("$Color")),
            crate::expr::Op::Mul,
            crate::expr::Op::End,
        ])
        .encode();
        m.set(Kind::Dynamic, "g_flSelfIllumScale1", Value::Expression(&code)).unwrap();
        assert!(m.sync_render_attributes(&["$COLOR", "$SELFILLUM"]).unwrap().is_empty());
        assert_eq!(m.render_attributes(), ["$SELFILLUM", "$COLOR"]);
        let out = m.to_bytes().unwrap();
        assert_eq!(Material::parse(&out).unwrap().render_attributes(), ["$SELFILLUM", "$COLOR"]);
        // In step already: nothing moves.
        let before = m.to_bytes().unwrap();
        m.sync_render_attributes(&[]).unwrap();
        assert_eq!(m.to_bytes().unwrap(), before);
    }

    #[test]
    fn a_repoint_resorts_rerl_and_the_child_list() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        // a.vtex (g_tColor) moves after b.vtex (g_tNormal): both lists re-sort.
        m.set_texture("g_tColor", "materials/test/z.vtex").unwrap();
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        let names: Vec<_> = back.references().unwrap().iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["materials/test/b.vtex", "materials/test/z.vtex"]);
        assert_eq!(back.child_resources(), ["materials/test/b.vtex", "materials/test/z.vtex"]);
        // And back: both sorted again.
        let mut m = back;
        m.set_texture("g_tColor", "materials/test/a.vtex").unwrap();
        assert_eq!(m.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn standalone_textures_stay_out_of_the_child_list() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        m.set_texture_as("g_tColor", "materials/test/own.vtex", TextureOrigin::Standalone).unwrap();
        assert_eq!(m.child_resources(), ["materials/test/b.vtex"]);
        assert_eq!(m.references().unwrap().len(), 2);
        // The slot keeps its origin on a plain repoint.
        m.set_texture("g_tColor", "materials/test/own2.vtex").unwrap();
        assert_eq!(m.child_resources(), ["materials/test/b.vtex"]);
        // A compiled texture is listed again.
        m.set_texture_as("g_tColor", "materials/test/a.vtex", TextureOrigin::Compiled).unwrap();
        assert_eq!(m.to_bytes().unwrap(), bytes);
        m.insert_texture("g_tMetalness", "materials/test/m.vtex", TextureOrigin::Standalone).unwrap();
        assert_eq!(m.child_resources(), ["materials/test/a.vtex", "materials/test/b.vtex"]);
        assert_eq!(m.references().unwrap().len(), 3);
        m.remove(Kind::Texture, "g_tMetalness").unwrap();
        assert_eq!(m.to_bytes().unwrap(), bytes);
    }

    #[test]
    fn lists_past_255_items_use_the_long_array() {
        let bytes = sample();
        let mut m = Material::parse(&bytes).unwrap();
        let names: Vec<String> = (0..253).map(|i| format!("g_flX{i:03}")).collect();
        for n in &names {
            m.insert(Kind::Float, n, Value::Float(0.5)).unwrap();
        }
        assert_eq!(m.len(Kind::Float), 256);
        let ty = |m: &Material<'_>| member(&m.data().root, "m_floatParams").unwrap().ty;
        assert_eq!(ty(&m), WireType::ArrayTyped);
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        assert_eq!(back.len(Kind::Float), 256);
        assert_eq!(ty(&back), WireType::ArrayTyped);
        assert_eq!(back.get(Kind::Float, "g_flX252"), Some(Value::Float(0.5)));
        // 255 items fit the byte-length array again.
        m.remove(Kind::Float, "g_flX000").unwrap();
        assert_eq!(ty(&m), WireType::ArrayTypedByteLength);
        for n in &names[1..] {
            m.remove(Kind::Float, n).unwrap();
        }
        assert_eq!(m.to_bytes().unwrap(), bytes);
    }
}
