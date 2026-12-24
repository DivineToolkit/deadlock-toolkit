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

/// `file` with `member` of its `kind` block made an empty typed array, which the encoder refuses: written with one item,
/// then the count, the only byte two items change, is zeroed.
pub(crate) fn with_empty_typed(file: &[u8], kind: FourCC, member: &str) -> Vec<u8> {
    let res = s2_resource::Resource::parse(file).unwrap();
    let block = |count| {
        let mut doc = s2_kv3::decode(res.find(kind).unwrap().1).unwrap();
        doc.header.compression = Compression::None;
        let Val::Object(m) = &mut doc.root.value else { panic!("not an object") };
        let node = &mut m.iter_mut().find(|(k, _)| k.as_str() == member).unwrap().1;
        node.ty = s2_kv3::WireType::ArrayTypedAux;
        node.value = Val::Typed(s2_kv3::Typed { elem: s2_kv3::WireType::True, flag: None, items: vec![Val::None; count] });
        doc.encode().unwrap()
    };
    let (mut one, two) = (block(1), block(2));
    let at: Vec<usize> = (0..one.len()).filter(|&i| one[i] != two[i]).collect();
    assert_eq!((one.len(), at.len()), (two.len(), 1));
    one[at[0]] = 0;
    let mut out = res.to_buf();
    out.replace_kind(kind, one).unwrap();
    out.encode()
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

/// A clip of static tracks only: its frames store no words, so it stays small whatever the counts.
pub(crate) fn still_clip(frames: u32, tracks: usize) -> Vec<u8> {
    let v = with(&clip_value(&[], frames), "m_compressedPoseOffsets", arr(vec![Value::UInt(0); frames as usize]));
    file(&with(&v, "m_trackCompressionSettings", arr(vec![track(true, true, true, 0.0, 0); tracks])))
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

/// Counts what the current thread allocates.
pub(crate) mod heap {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local!(static HELD: Cell<(isize, isize)> = const { Cell::new((0, 0)) });

    struct Counting;

    fn add(n: isize) {
        let _ = HELD.try_with(|h| {
            let (now, peak) = h.get();
            h.set((now + n, peak.max(now + n)));
        });
    }

    // SAFETY: every call goes to the system allocator unchanged.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            add(l.size() as isize);
            System.alloc(l)
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            add(-(l.size() as isize));
            System.dealloc(p, l)
        }
    }

    #[global_allocator]
    static COUNTING: Counting = Counting;

    /// What `f` returns and the most bytes it held at once.
    pub(crate) fn measure<T>(f: impl FnOnce() -> T) -> (T, usize) {
        let base = HELD.with(|h| {
            let (now, _) = h.get();
            h.set((now, now));
            now
        });
        let out = f();
        let (_, peak) = HELD.with(Cell::get);
        (out, usize::try_from(peak - base).unwrap())
    }
}

/// `clean` with an empty typed array in `RED2` and one in `DATA`'s `member`, and the blocks `written` must hold the
/// values of `clean` again, strictly read.
pub(crate) fn both_blocks_empty_typed(clean: &[u8], member: &str) -> Vec<u8> {
    let f = with_empty_typed(clean, FourCC::RED2, "m_InputDependencies");
    with_empty_typed(&f, FourCC::DATA, member)
}

pub(crate) fn assert_same_values(written: &[u8], clean: &[u8]) {
    let (a, b) = (s2_resource::Resource::parse(written).unwrap(), s2_resource::Resource::parse(clean).unwrap());
    for kind in [FourCC::RED2, FourCC::DATA] {
        let root = |r: &s2_resource::Resource<'_>| s2_kv3::decode(r.find(kind).unwrap().1).unwrap().root;
        assert_eq!(root(&a), root(&b), "{kind}");
    }
}
