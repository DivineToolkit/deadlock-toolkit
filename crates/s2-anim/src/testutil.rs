//! Hand-made skeletons and clips shaped like the game's.

use s2_kv3::{Compression, Document, Guid, Header, Node, Value, Version};
use s2_resource::{FourCC, ResourceBuf};

pub(crate) fn kv3(v: &Value) -> Vec<u8> {
    let header = Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 };
    Document::new(header, Node::from_value(v, Version::V5).unwrap()).encode().unwrap()
}

pub(crate) fn obj(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

pub(crate) fn s(v: &str) -> Value {
    Value::String(v.into())
}

pub(crate) fn d(v: f64) -> Value {
    Value::Double(v)
}

pub(crate) fn arr(v: Vec<Value>) -> Value {
    Value::Array(v)
}

pub(crate) fn floats(f: &[f64]) -> Value {
    arr(f.iter().map(|&x| d(x)).collect())
}

/// Resource version 0 with `RED2` then `DATA`, as the game's skeletons.
pub(crate) fn file(data: &Value) -> Vec<u8> {
    let mut buf = ResourceBuf::new(0);
    buf.push(FourCC::RED2, kv3(&obj(vec![("m_InputDependencies", arr(vec![]))]))).unwrap();
    buf.push(FourCC::DATA, kv3(data)).unwrap();
    buf.encode()
}

pub(crate) const IDENTITY: [f64; 8] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

/// Root, then a bone 10 units up turned 90 degrees about z.
pub(crate) fn skeleton_value() -> Value {
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let up = [0.0, 0.0, 10.0, 1.0, 0.0, 0.0, h, h];
    let mask = obj(vec![
        ("m_ID", s("upper")),
        ("m_primaryWeightList", obj(vec![("m_skeletonName", s("models/t/t.vnmskel")), ("m_boneIDs", arr(vec![s("spine")])), ("m_weights", floats(&[0.5]))])),
        ("m_secondaryWeightLists", arr(vec![])),
    ]);
    obj(vec![
        ("m_ID", s("models/t/t.vnmskel")),
        ("m_boneIDs", arr(vec![s("root_motion"), s("spine")])),
        ("m_parentIndices", arr(vec![Value::Int(-1), Value::Int(0)])),
        ("m_parentSpaceReferencePose", arr(vec![floats(&IDENTITY), floats(&up)])),
        ("m_modelSpaceReferencePose", arr(vec![floats(&IDENTITY), floats(&up)])),
        ("m_numBonesToSampleAtLowLOD", Value::Int(2)),
        ("m_bIsPropSkeleton", Value::Bool(false)),
        ("m_maskDefinitions", arr(vec![mask])),
        ("m_secondarySkeletons", arr(vec![])),
        ("m_floatChannelSets", arr(vec![])),
        ("m_gameplayRelevantBoneIndices", arr(vec![])),
        ("m_nSpecialDependencyHash", Value::Int(938543223)),
    ])
}

/// Replaces one top-level member.
pub(crate) fn with(v: &Value, key: &str, new: Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), if k == key { new.clone() } else { x.clone() })).collect()),
        other => other.clone(),
    }
}
