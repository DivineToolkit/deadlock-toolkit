//! Hand-made skeletons and clips shaped like the game's.

use s2_kv3::{Compression, Document, Flag, Guid, Header, Node, Val, Value, Version};

// Resource names carry the flags the game's saver writes.
fn flags(v: &mut Val) {
    match v {
        Val::Object(m) => {
            for (k, n) in m.iter_mut() {
                match k.as_str() {
                    "m_skeleton" | "m_hParticleSystem" => n.flag = Some(Flag::Resource),
                    "m_skeletonName" => n.flag = Some(Flag::ResourceName),
                    _ => {}
                }
                flags(&mut n.value);
            }
        }
        Val::Array(a) => a.iter_mut().for_each(|n| flags(&mut n.value)),
        Val::Typed(t) => t.items.iter_mut().for_each(flags),
        _ => {}
    }
}
use s2_resource::{FourCC, ResourceBuf};

pub(crate) fn kv3(v: &Value) -> Vec<u8> {
    let header = Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 };
    let mut root = Node::from_value(v, Version::V5).unwrap();
    flags(&mut root.value);
    let doc = Document::new(header, root);
    doc.encode().unwrap()
}

pub(crate) fn obj(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

pub(crate) fn s(v: &str) -> Value {
    Value::String(v.into())
}

/// A float field as the saver stores it: an `f32` widened to a double.
pub(crate) fn d(v: f64) -> Value {
    Value::Double(f64::from(v as f32))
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

fn range(start: f64, length: f64) -> Value {
    obj(vec![("m_flRangeStart", d(start)), ("m_flRangeLength", d(length))])
}

fn pct(v: f64) -> Value {
    obj(vec![("m_flValue", d(v))])
}

/// A track: static flags for rotation, translation, scale; ranges start at `base` with length 2.
pub(crate) fn track(rs: bool, ts: bool, ss: bool, base: f64, read_offset: i64) -> Value {
    let h = std::f64::consts::FRAC_1_SQRT_2;
    obj(vec![
        ("m_translationRangeX", range(base, 2.0)),
        ("m_translationRangeY", range(base + 1.0, 2.0)),
        ("m_translationRangeZ", range(base + 2.0, 2.0)),
        ("m_scaleRange", range(1.0, 0.5)),
        ("m_nTrackReadOffset", Value::Int(read_offset)),
        ("m_constantRotation", floats(&[0.0, 0.0, h, h])),
        ("m_bIsRotationStatic", Value::Bool(rs)),
        ("m_bIsTranslationStatic", Value::Bool(ts)),
        ("m_bIsScaleStatic", Value::Bool(ss)),
    ])
}

/// Three tracks (static; animated rotation; animated translation and scale), 7 words per frame.
pub(crate) fn clip_value(words: &[u16], frames: u32) -> Value {
    let blob: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let foot =
        obj(vec![("_class", s("CNmFootEvent")), ("m_flStartTime", pct(0.25)), ("m_flDuration", pct(0.0)), ("m_syncID", s("")), ("m_phase", s("LeftFootDown"))]);
    let sync = obj(vec![("m_ID", s("")), ("m_startTime", pct(0.0)), ("m_duration", pct(1.0))]);
    obj(vec![
        ("m_skeleton", s("models/t/t.vnmskel")),
        ("m_nNumFrames", Value::UInt(u64::from(frames))),
        ("m_flDuration", d(f64::from(frames.saturating_sub(1)) / 30.0)),
        ("m_compressedPoseData", Value::Blob(blob)),
        ("m_trackCompressionSettings", arr(vec![track(true, true, true, 0.0, 0), track(false, true, true, 0.0, 0), track(true, false, false, 10.0, 3)])),
        ("m_compressedPoseOffsets", arr((0..frames).map(|f| Value::UInt(u64::from(f) * 7)).collect())),
        ("m_secondaryAnimations", arr(vec![])),
        ("m_floatChannelData", arr(vec![])),
        ("m_syncTrack", obj(vec![("m_syncEvents", arr(vec![sync])), ("m_nStartEventOffset", Value::Int(0))])),
        (
            "m_rootMotion",
            obj(vec![
                ("m_transforms", arr(vec![floats(&IDENTITY)])),
                ("m_nNumFrames", Value::Int(i64::from(frames))),
                ("m_flAverageLinearVelocity", d(0.0)),
                ("m_flAverageAngularVelocityRadians", d(0.0)),
                ("m_totalDelta", floats(&IDENTITY)),
            ]),
        ),
        ("m_bIsAdditive", Value::Bool(false)),
        ("m_modelSpaceSamplingChain", arr(vec![])),
        ("m_modelSpaceBoneSamplingIndices", arr(vec![])),
        ("m_events", arr(vec![foot])),
    ])
}
