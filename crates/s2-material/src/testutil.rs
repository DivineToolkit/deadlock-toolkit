//! Small hand-made materials for unit tests.

use s2_kv3::{Compression, Document, Flag, Guid, Header, Node, Val, Value as Kv, Version, WireType};
use s2_resource::rerl::{self, ExtRef};
use s2_resource::{FourCC, ResourceBuf};

pub fn doc(v: Kv, version: Version) -> Document {
    let header = Header { version, format: Guid::GENERIC, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 };
    let mut root = Node::from_value(&v, version).unwrap();
    flag_textures(&mut root);
    Document::new(header, root)
}

// `m_pValue` strings carry the resource flag, as the compiler writes them.
fn flag_textures(n: &mut Node) {
    if let Val::Object(m) = &mut n.value {
        for (k, child) in m.iter_mut() {
            if k == "m_textureParams" || k == "m_textureAttributes" {
                if let Val::Typed(t) = &mut child.value {
                    for item in &mut t.items {
                        if let Val::Object(fields) = item {
                            for (fk, fv) in fields.iter_mut() {
                                if fk == "m_pValue" {
                                    fv.flag = Some(Flag::Resource);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn set_member(v: &mut Kv, key: &str, value: Kv) {
    if let Kv::Object(m) = v {
        if let Some(slot) = m.iter_mut().find(|(k, _)| k == key) {
            slot.1 = value;
        }
    }
}

fn s(x: &str) -> Kv {
    Kv::String(x.into())
}

fn item(name: &str, key: &str, value: Kv) -> Kv {
    Kv::Object(vec![("m_name".into(), s(name)), (key.into(), value)])
}

fn vec4(v: [f64; 4]) -> Kv {
    Kv::Array(v.iter().map(|x| Kv::Double(*x)).collect())
}

/// A material as the compiler lays it out; every list sorted by name.
#[derive(Debug, Clone)]
pub struct Mat {
    pub version: Version,
    pub ints: Vec<(&'static str, i64)>,
    pub floats: Vec<(&'static str, f64)>,
    pub vectors: Vec<(&'static str, [f64; 4])>,
    pub textures: Vec<(&'static str, &'static str)>,
    pub dynamic: Vec<(&'static str, Vec<u8>)>,
    pub int_attributes: Vec<(&'static str, i64)>,
    pub string_attributes: Vec<(&'static str, &'static str)>,
    pub render_attributes: Vec<&'static str>,
}

impl Mat {
    pub fn sample() -> Self {
        Mat {
            version: Version::V5,
            ints: vec![("F_ALPHA_TEST", 1), ("F_SELF_ILLUM", 0), ("g_nCount", -7)],
            floats: vec![("g_flAlphaTestReference1", 0.25), ("g_flSelfIllumScale1", 1.0), ("TextureBias", 0.0)],
            vectors: vec![("g_vColorTint1", [1.0, 0.5, 0.0, 0.0])],
            textures: vec![("g_tColor", "materials/test/a.vtex"), ("g_tNormal", "materials/test/b.vtex")],
            dynamic: vec![("g_flSelfIllumScale1", vec![0x19, 1, 2, 3, 4, 0])],
            int_attributes: vec![("RepresentativeTextureHeight", 512), ("RepresentativeTextureWidth", 512)],
            string_attributes: vec![("PhysicsSurfaceProperties", "metal")],
            render_attributes: vec!["$SELFILLUM"],
        }
    }

    pub fn data_value(&self) -> Kv {
        let list = |items: Vec<Kv>| Kv::Array(items);
        Kv::Object(vec![
            ("m_materialName".into(), s("materials/test/sample.vmat")),
            ("m_shaderName".into(), s("pbr.vfx")),
            ("m_intParams".into(), list(self.ints.iter().map(|(n, v)| item(n, "m_nValue", Kv::Int(*v))).collect())),
            ("m_floatParams".into(), list(self.floats.iter().map(|(n, v)| item(n, "m_flValue", Kv::Double(*v))).collect())),
            ("m_vectorParams".into(), list(self.vectors.iter().map(|(n, v)| item(n, "m_value", vec4(*v))).collect())),
            ("m_textureParams".into(), list(self.textures.iter().map(|(n, v)| item(n, "m_pValue", s(v))).collect())),
            ("m_dynamicParams".into(), list(self.dynamic.iter().map(|(n, v)| item(n, "m_value", Kv::Blob(v.clone()))).collect())),
            ("m_dynamicTextureParams".into(), list(vec![])),
            ("m_intAttributes".into(), list(self.int_attributes.iter().map(|(n, v)| item(n, "m_nValue", Kv::Int(*v))).collect())),
            ("m_floatAttributes".into(), list(vec![])),
            ("m_vectorAttributes".into(), list(vec![])),
            ("m_textureAttributes".into(), list(vec![])),
            ("m_stringAttributes".into(), list(self.string_attributes.iter().map(|(n, v)| item(n, "m_value", s(v))).collect())),
            ("m_renderAttributesUsed".into(), list(self.render_attributes.iter().map(|v| s(v)).collect())),
        ])
    }

    fn sorted_textures(&self) -> Vec<String> {
        let mut t: Vec<String> = self.textures.iter().map(|(_, v)| v.to_string()).collect();
        t.sort();
        t
    }

    pub fn red2_value(&self) -> Kv {
        Kv::Object(vec![
            ("m_InputDependencies".into(), Kv::Array(vec![])),
            ("m_ChildResourceList".into(), Kv::Array(self.sorted_textures().iter().map(|t| s(t)).collect())),
            ("m_SearchableUserData".into(), Kv::Object(vec![("shader".into(), s("pbr.vfx"))])),
        ])
    }

    /// RERL (when a texture is named), RED2, DATA, INSG, as the game's files have them.
    pub fn build(&self) -> Vec<u8> {
        let mut buf = ResourceBuf::new(1);
        let mut refs: Vec<ExtRef> = self.sorted_textures().iter().map(|t| ExtRef::named(t)).collect();
        refs.dedup();
        if !refs.is_empty() {
            buf.push(FourCC::RERL, rerl::write(&refs)).unwrap();
        }
        buf.push(FourCC::RED2, doc(self.red2_value(), self.version).encode().unwrap()).unwrap();
        buf.push(FourCC::DATA, doc(self.data_value(), self.version).encode().unwrap()).unwrap();
        let insg = Kv::Object(vec![("m_elems".into(), Kv::Array(vec![]))]);
        buf.push(FourCC::INSG, doc(insg, self.version).encode().unwrap()).unwrap();
        buf.encode()
    }
}

/// A file whose only block is this DATA.
pub fn with_data(d: &Document) -> Vec<u8> {
    let mut buf = ResourceBuf::new(1);
    buf.push(FourCC::DATA, d.encode().unwrap()).unwrap();
    buf.encode()
}

/// The wire type of an item's value, for checking the encoder's choices.
pub fn value_type_of(d: &Document, list: &str, name: &str, key: &str) -> Option<WireType> {
    let Val::Object(m) = &d.root.value else { return None };
    let (_, l) = m.iter().find(|(k, _)| k == list)?;
    let Val::Typed(t) = &l.value else { return None };
    t.items.iter().find_map(|i| {
        let Val::Object(f) = i else { return None };
        let named = f.iter().any(|(k, n)| k == "m_name" && n.value == Val::String(name.into()));
        if named {
            f.iter().find(|(k, _)| k == key).map(|(_, n)| n.ty)
        } else {
            None
        }
    })
}
