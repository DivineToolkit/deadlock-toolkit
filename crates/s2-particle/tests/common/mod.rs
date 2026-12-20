//! Small hand-made particle files.
#![allow(dead_code, reason = "each test file uses part of it")]

use s2_kv3::{Compression, Document, Flag, Guid, Header, Node, Typed, Val, Version, WireType};
use s2_particle::Format;
use s2_resource::{FourCC, ResourceBuf};

pub fn s(v: &str) -> Node {
    Node::new(WireType::String, Val::String(v.into()))
}

pub fn res(v: &str) -> Node {
    Node { ty: WireType::String, flag: Some(Flag::Resource), value: Val::String(v.into()) }
}

pub fn int(v: i64) -> Node {
    Node::new(WireType::Int32, Val::Int(v))
}

pub fn dbl(v: f64) -> Node {
    Node::new(WireType::Double, Val::Double(v))
}

pub fn obj(members: Vec<(&str, Node)>) -> Node {
    Node::new(WireType::Object, Val::Object(members.into_iter().map(|(k, n)| (k.to_owned(), n)).collect()))
}

pub fn class(name: &str, mut members: Vec<(&str, Node)>) -> Node {
    members.insert(0, ("_class", s(name)));
    obj(members)
}

pub fn arr(items: Vec<Node>) -> Node {
    Node::new(WireType::Array, Val::Array(items))
}

/// A list as v5 stores it: one typed array of objects.
pub fn typed_objects(items: Vec<Node>) -> Node {
    Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Object, flag: None, items: items.into_iter().map(|n| n.value).collect() }))
}

pub fn vec3(v: [f64; 3]) -> Node {
    Node::new(WireType::ArrayTypedAux, Val::Typed(Typed { elem: WireType::Double, flag: None, items: v.iter().map(|d| Val::Double(*d)).collect() }))
}

pub fn definition(members: Vec<(&str, Node)>) -> Node {
    class("CParticleSystemDefinition", members)
}

pub fn block(root: Node, version: Version, format: Format) -> Vec<u8> {
    let header = Header { version, format: format.guid().unwrap_or(Guid::GENERIC), compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 };
    Document::new(header, root).encode().unwrap_or_else(|e| panic!("{e}"))
}

pub fn file_with(resource_version: u16, data: Option<Vec<u8>>) -> Vec<u8> {
    let mut buf = ResourceBuf::new(resource_version);
    buf.push(FourCC::RED2, b"red2 bytes".to_vec()).unwrap_or_else(|e| panic!("{e}"));
    if let Some(d) = data {
        buf.push(FourCC::DATA, d).unwrap_or_else(|e| panic!("{e}"));
    }
    buf.encode()
}

pub fn file(root: Node, version: Version, format: Format) -> Vec<u8> {
    file_with(1, Some(block(root, version, format)))
}

/// A small system with every kind of list entry, a child and references.
pub fn sample() -> Node {
    definition(vec![
        ("m_nBehaviorVersion", int(12)),
        ("m_nMaxParticles", int(32)),
        ("m_Emitters", typed_objects(vec![class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", dbl(5.0))])])),
        (
            "m_Renderers",
            typed_objects(vec![class(
                "C_OP_RenderSprites",
                vec![("m_vecTexturesInput", typed_objects(vec![obj(vec![("m_hTexture", res("materials/a.vtex"))])]))],
            )]),
        ),
        ("m_Operators", arr(vec![Node::new(WireType::Null, Val::None), class("C_OP_Decay", vec![])])),
        ("m_Children", typed_objects(vec![obj(vec![("m_ChildRef", res("particles/child.vpcf")), ("m_bEndCap", Node::new(WireType::True, Val::None))])])),
    ])
}
