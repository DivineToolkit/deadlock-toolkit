//! What reading a small file that names a lot may hold.

use s2_kv3::Value;
use s2_resource::{FourCC, ResourceBuf};

use crate::testutil::{arr, clip_value, file, heap, kv3, obj, s, skeleton_value, with};
use crate::{Clip, EmbeddedAnimations, Limits, Result, Skeleton};

const LIMIT: usize = 12 << 20;

// Text that does not compress, so the block may decode to the whole limit.
fn noise() -> Value {
    let mut x = 1u32;
    let text: String = (0..20_000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            char::from(b'!' + (x >> 24) as u8 % 90)
        })
        .collect();
    s(&text)
}

// 300,000 items that take a byte each in the file, before packing.
fn many() -> Value {
    arr(vec![Value::Bool(true); 300_000])
}

fn assert_bounded(what: &str, f: &[u8], read: impl Fn(&[u8]) -> Result<()>) {
    let (r, held) = heap::measure(|| read(f));
    println!("{what}: {} byte file, {:.1} MiB held, {r:?}", f.len(), held as f64 / 1048576.0);
    assert!(f.len() < 500_000);
    assert!(held < LIMIT + (1 << 20), "{what}: {held} bytes held under a limit of {LIMIT}");
}

#[test]
fn a_skeleton_stays_within_its_limit() {
    let base = with(&skeleton_value(), "m_ID", noise());
    for key in ["m_maskDefinitions", "m_secondarySkeletons", "m_floatChannelSets", "m_gameplayRelevantBoneIndices", "m_boneIDs"] {
        assert_bounded(key, &file(&with(&base, key, many())), |f| Skeleton::parse_with(f, Limits::new(LIMIT as u64)).map(drop));
    }
}

#[test]
fn a_clip_stays_within_its_limit() {
    let base = with(&clip_value(&[0; 14], 2), "m_skeleton", noise());
    for key in ["m_trackCompressionSettings", "m_compressedPoseOffsets", "m_events", "m_secondaryAnimations", "m_modelSpaceSamplingChain"] {
        assert_bounded(key, &file(&with(&base, key, many())), |f| Clip::parse_with(f, Limits::new(LIMIT as u64)).map(drop));
    }
}

#[test]
fn embedded_animations_stay_within_their_limit() {
    let anims = obj(vec![("noise", noise()), ("m_animArray", arr(vec![])), ("m_decoderArray", arr(vec![])), ("m_segmentArray", arr(vec![]))]);
    let key = obj(vec![("noise", noise()), ("m_boneArray", arr(vec![])), ("m_dataChannelArray", arr(vec![]))]);
    let model = |anims: &Value, key: &Value| {
        let mut buf = ResourceBuf::new(0);
        buf.push(FourCC::ANIM, kv3(anims)).unwrap();
        buf.push(FourCC::AGRP, kv3(&obj(vec![("m_decodeKey", key.clone())]))).unwrap();
        buf.encode()
    };
    let read = |f: &[u8]| EmbeddedAnimations::parse_with(f, Limits::new(LIMIT as u64)).map(drop);
    read(&model(&anims, &key)).unwrap();
    for name in ["m_animArray", "m_decoderArray", "m_segmentArray"] {
        assert_bounded(name, &model(&with(&anims, name, many()), &key), read);
    }
    for name in ["m_boneArray", "m_dataChannelArray"] {
        assert_bounded(name, &model(&anims, &with(&key, name, many())), read);
    }
    // Items that read: two channels of elements, each with a name, an id and a place in the id map.
    let n = 50_000i64;
    let channel = obj(vec![
        ("m_szChannelClass", s("BoneChannel")),
        ("m_szVariableName", s("Angle")),
        ("m_szElementNameArray", arr(vec![s("b"); n as usize])),
        ("m_nElementIndexArray", arr((0..n).map(Value::Int).collect())),
    ]);
    assert_bounded("elements", &model(&anims, &with(&key, "m_dataChannelArray", arr(vec![channel; 2]))), read);
}
