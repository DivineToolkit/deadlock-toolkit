//! `Clip::from_poses` over mutated and extreme input: an error or a clip that writes and reads back, never a panic,
//! and nothing held beyond what the input's size calls for.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};

use s2_anim::{Clip, Limits, Skeleton, Transform};
use s2_kv3::{Compression, Document, Flag, Guid, Header, Node, Val, Value, Version};
use s2_resource::{FourCC, ResourceBuf};

thread_local! {
    static HELD: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
}

struct Counting;

fn add(n: isize) {
    // The thread's cell is gone while it shuts down.
    let _ = HELD.try_with(|h| {
        let (now, peak) = h.get();
        h.set((now + n, peak.max(now + n)));
    });
}

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        add(l.size() as isize);
        // SAFETY: the caller's contract.
        unsafe { System.alloc(l) }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        add(-(l.size() as isize));
        // SAFETY: the caller's contract.
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn obj(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

fn s(v: &str) -> Value {
    Value::String(v.into())
}

fn arr(v: Vec<Value>) -> Value {
    Value::Array(v)
}

fn floats(f: &[f64]) -> Value {
    arr(f.iter().map(|&x| Value::Double(x)).collect())
}

fn file(data: &Value) -> Vec<u8> {
    let header = Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 };
    let mut root = Node::from_value(data, Version::V5).unwrap();
    if let Val::Object(m) = &mut root.value {
        for (_, n) in m.iter_mut().filter(|(k, _)| k == "m_skeleton") {
            n.flag = Some(Flag::Resource);
        }
    }
    let mut buf = ResourceBuf::new(0);
    buf.push(FourCC::DATA, Document::new(header, root).encode().unwrap()).unwrap();
    buf.encode()
}

const IDENTITY: [f64; 8] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
const NAME: &str = "models/t/t.vnmskel";

fn skeleton(bones: usize) -> Skeleton {
    let poses = || arr((0..bones).map(|_| floats(&IDENTITY)).collect());
    let v = obj(vec![
        ("m_ID", s(NAME)),
        ("m_boneIDs", arr((0..bones).map(|i| s(&format!("b{i}"))).collect())),
        ("m_parentIndices", arr((0..bones).map(|i| Value::Int(i as i64 - 1)).collect())),
        ("m_parentSpaceReferencePose", poses()),
        ("m_modelSpaceReferencePose", poses()),
        ("m_numBonesToSampleAtLowLOD", Value::Int(bones as i64)),
        ("m_bIsPropSkeleton", Value::Bool(false)),
        ("m_maskDefinitions", arr(vec![])),
        ("m_secondarySkeletons", arr(vec![])),
        ("m_floatChannelSets", arr(vec![])),
        ("m_gameplayRelevantBoneIndices", arr(vec![])),
        ("m_nSpecialDependencyHash", Value::Int(1)),
    ]);
    Skeleton::parse(&file(&v)).unwrap()
}

/// A one-frame clip of still tracks; `secondary` gives it content the builder does not take over.
fn template(tracks: usize, secondary: bool) -> Clip {
    let range = || obj(vec![("m_flRangeStart", Value::Double(0.0)), ("m_flRangeLength", Value::Double(1.0))]);
    let track = obj(vec![
        ("m_translationRangeX", range()),
        ("m_translationRangeY", range()),
        ("m_translationRangeZ", range()),
        ("m_scaleRange", range()),
        ("m_nTrackReadOffset", Value::Int(0)),
        ("m_constantRotation", floats(&[0.0, 0.0, 0.0, 1.0])),
        ("m_bIsRotationStatic", Value::Bool(true)),
        ("m_bIsTranslationStatic", Value::Bool(true)),
        ("m_bIsScaleStatic", Value::Bool(true)),
    ]);
    let v = obj(vec![
        ("m_skeleton", s(NAME)),
        ("m_nNumFrames", Value::UInt(1)),
        ("m_flDuration", Value::Double(0.0)),
        ("m_compressedPoseData", Value::Blob(Vec::new())),
        ("m_trackCompressionSettings", arr(vec![track; tracks])),
        ("m_compressedPoseOffsets", arr(vec![Value::UInt(0)])),
        ("m_secondaryAnimations", arr(if secondary { vec![Value::Int(1)] } else { vec![] })),
        ("m_floatChannelData", arr(vec![])),
        ("m_syncTrack", obj(vec![("m_syncEvents", arr(vec![])), ("m_nStartEventOffset", Value::Int(0))])),
        (
            "m_rootMotion",
            obj(vec![
                ("m_transforms", arr(vec![floats(&IDENTITY)])),
                ("m_nNumFrames", Value::Int(1)),
                ("m_flAverageLinearVelocity", Value::Double(0.0)),
                ("m_flAverageAngularVelocityRadians", Value::Double(0.0)),
                ("m_totalDelta", floats(&IDENTITY)),
            ]),
        ),
        ("m_bIsAdditive", Value::Bool(false)),
        ("m_modelSpaceSamplingChain", arr(vec![])),
        ("m_modelSpaceBoneSamplingIndices", arr(vec![])),
        ("m_events", arr(vec![])),
    ]);
    Clip::parse(&file(&v)).unwrap()
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }

    /// -1 to 1.
    fn unit(&mut self) -> f32 {
        (self.next() % 20_001) as f32 / 10_000.0 - 1.0
    }
}

const EXTREME: [f32; 20] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    1e-4,
    -1e-4,
    65535.0,
    16_777_216.0,
    1e20,
    -1e20,
    1e38,
    -1e38,
    f32::MAX,
    f32::MIN,
    f32::MIN_POSITIVE,
    f32::EPSILON,
    1e-45,
    f32::NAN,
    f32::INFINITY,
    f32::NEG_INFINITY,
];

/// How a case draws its numbers: `rough` in a thousand is an extreme or a random bit pattern.
fn number(r: &mut Rng, rough: usize, spread: f32) -> f32 {
    if r.below(1000) < rough {
        if r.one_in(4) {
            f32::from_bits(r.next() as u32)
        } else {
            r.pick(&EXTREME)
        }
    } else {
        r.unit() * spread
    }
}

fn rotation(r: &mut Rng, rough: usize) -> [f32; 4] {
    if r.below(1000) < rough {
        return std::array::from_fn(|_| number(r, 500, 1.0));
    }
    let q: [f32; 4] = std::array::from_fn(|_| r.unit());
    let len = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    if len < 1e-3 {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        q.map(|c| c / len)
    }
}

fn frames(r: &mut Rng, bones: usize) -> Vec<Vec<Transform>> {
    let count = r.pick(&[0, 1, 1, 2, 2, 3, 3, 7, 64]);
    let rough = r.pick(&[0, 0, 1, 20, 300, 1000]);
    let spread = r.pick(&[1e-5, 1.0, 100.0, 1e6]);
    let ragged = r.one_in(6);
    // A base pose that later frames hold or leave, so tracks come out static, flat and moving.
    let pose = |r: &mut Rng| Transform {
        translation: std::array::from_fn(|_| number(r, rough, spread)),
        scale: number(r, rough, spread),
        rotation: rotation(r, rough),
    };
    let base: Vec<Transform> = (0..bones).map(|_| pose(r)).collect();
    (0..count)
        .map(|_| {
            let width = if ragged && r.one_in(3) { r.pick(&[0, bones.saturating_sub(1), bones + 1, 2 * bones + 3]) } else { bones };
            (0..width)
                .map(|t| {
                    let mut x = base.get(t).copied().unwrap_or(Transform::IDENTITY);
                    let new = pose(r);
                    if r.one_in(3) {
                        x.translation[r.below(3)] = new.translation[0];
                    }
                    if r.one_in(4) {
                        x.scale = new.scale;
                    }
                    if r.one_in(3) {
                        x.rotation = new.rotation;
                    }
                    x
                })
                .collect()
        })
        .collect()
}

fn duration(r: &mut Rng) -> f32 {
    if r.one_in(2) {
        0.0
    } else {
        number(r, 300, 10.0).abs()
    }
}

/// How far decoded poses are from the input: translation and scale beyond their channel's step, in steps, and the
/// largest difference of a rotation component, the sign of the whole rotation aside.
fn distance(got: &[Vec<Transform>], want: &[Vec<Transform>]) -> (f64, f64) {
    let (mut steps, mut turn) = (0.0f64, 0.0f64);
    for t in 0..want[0].len() {
        for c in 0..4 {
            let of = |x: &Transform| f64::from(if c < 3 { x.translation[c] } else { x.scale });
            let (lo, hi) = want.iter().map(|f| of(&f[t])).fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            // A channel that moves less than 1e-4 is stored as still; the rest is 16 bits of its span, in `f32`.
            let step = ((hi - lo) / 65535.0).max(1e-4).max(lo.abs().max(hi.abs()) * f64::from(f32::EPSILON));
            steps = got.iter().zip(want).map(|(g, w)| (of(&g[t]) - of(&w[t])).abs() / step).fold(steps, f64::max);
        }
        for (g, w) in got.iter().zip(want) {
            let (g, w) = (g[t].rotation.map(f64::from), w[t].rotation.map(f64::from));
            let sign = if g.iter().zip(w).map(|(a, b)| a * b).sum::<f64>() < 0.0 { -1.0 } else { 1.0 };
            turn = g.iter().zip(w).map(|(a, b)| (a * sign - b).abs()).fold(turn, f64::max);
        }
    }
    (steps, turn)
}

/// Builds and, when the builder accepts, holds the result to what a clip must be. Says whether it was accepted.
fn run(case: &str, t: &Clip, sk: &Skeleton, frames: &[Vec<Transform>], duration: f32, additive: bool) -> bool {
    let size: usize = frames.iter().map(|f| 1 + f.len()).sum::<usize>() + sk.bones().len();
    let base = HELD.with(|h| {
        let (now, _) = h.get();
        h.set((now, now));
        now
    });
    let built = catch_unwind(AssertUnwindSafe(|| Clip::from_poses(t, sk, frames, duration, additive)));
    let held = HELD.with(|h| h.get().1) - base;
    let built = built.unwrap_or_else(|_| panic!("{case}: panic; duration {duration}, additive {additive}, frames {frames:?}"));
    assert!(held >= 0 && (held as usize) < (1 << 20) + 128 * size, "{case}: {held} bytes held for {size} transforms and frames");
    let Ok(c) = built else { return false };
    let check = || {
        assert_eq!((c.frame_count() as usize, c.duration().to_bits(), c.is_additive()), (frames.len(), duration.to_bits(), additive));
        assert_eq!(c.tracks().len(), sk.bones().len());
        c.check().unwrap();
        let poses = c.frames().unwrap();
        let (steps, turn) = distance(&poses, frames);
        // Measured at most 1 step and 5.5e-5; a rotation the compiler takes for still (0.01 degrees) may be 8.7e-5 off.
        assert!(steps <= 1.001 && turn < 9e-5, "poses off by {steps} steps, a rotation by {turn}");
        assert!(poses.iter().flatten().all(|x| x.to_floats().iter().all(|v| v.is_finite())), "a pose decodes to a number that is not finite");
        let back = Clip::parse_with(&c.to_bytes().unwrap(), Limits::new(1 << 30)).unwrap();
        // By value: a written zero may lose its sign.
        assert_eq!(back.frames().unwrap(), poses);
    };
    catch_unwind(AssertUnwindSafe(check)).unwrap_or_else(|_| panic!("{case}: a bad result; duration {duration}, additive {additive}, frames {frames:?}"));
    true
}

#[test]
fn mutated_and_extreme_poses_are_an_error_or_a_good_clip() {
    let rigs: Vec<(Skeleton, Clip)> = [0, 1, 2, 5, 33].into_iter().map(|n| (skeleton(n), template(n, false))).collect();
    let (mut accepted, mut refused) = (0, 0);
    for seed in 1..=10_000u64 {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let (sk, t) = &rigs[r.below(rigs.len())];
        let poses = frames(&mut r, sk.bones().len());
        let (length, additive) = (duration(&mut r), r.one_in(2));
        if run(&format!("seed {seed}"), t, sk, &poses, length, additive) {
            accepted += 1;
        } else {
            refused += 1;
        }
    }
    println!("{accepted} accepted, {refused} refused");
    // Both sides are reached, or the fuzz says nothing.
    assert!(accepted > 1_000 && refused > 1_000, "{accepted} accepted, {refused} refused");
}

#[test]
fn every_extreme_value_in_every_channel() {
    let (sk, t) = (skeleton(2), template(2, false));
    let mut n = 0;
    for a in EXTREME {
        for b in EXTREME {
            for channel in 0..8 {
                let mut moving = vec![vec![Transform::IDENTITY; 2]; 2];
                for (frame, v) in [a, b].into_iter().enumerate() {
                    let mut f = moving[frame][1].to_floats();
                    f[channel] = v;
                    moving[frame][1] = Transform::from_floats(f);
                }
                run(&format!("channel {channel}: {a} then {b}"), &t, &sk, &moving, 1.0, false);
                n += 1;
            }
        }
    }
    assert_eq!(n, 3200);
}

#[test]
fn huge_counts() {
    let (sk, t) = (skeleton(2), template(2, false));
    let moving: Vec<Vec<Transform>> = (0..200_000).map(|i| vec![Transform::IDENTITY, Transform { scale: i as f32, ..Transform::IDENTITY }]).collect();
    assert!(run("200,000 frames", &t, &sk, &moving, 1.0, false));
    assert!(!run("200,000 empty frames", &t, &sk, &vec![Vec::new(); 200_000], 1.0, false));
    let mut late = moving.clone();
    late[199_999].pop();
    assert!(!run("a short last frame", &t, &sk, &late, 1.0, false));
    assert!(!run("a wide frame", &t, &sk, &[vec![Transform::IDENTITY; 1_000_000]], 0.0, false));
    // As many bones as a skeleton may have.
    let n = s2_anim::MAX_BONES;
    let (sk, t) = (skeleton(n), template(n, false));
    assert!(run("the most bones", &t, &sk, &[vec![Transform::IDENTITY; n]], 0.0, false));
}

#[test]
fn templates_that_do_not_fit_are_refused() {
    let poses = [vec![Transform::IDENTITY; 2]];
    assert!(!run("track count", &template(3, false), &skeleton(2), &poses, 0.0, false));
    assert!(!run("content the builder drops", &template(2, true), &skeleton(2), &poses, 0.0, false));
    assert!(!run("no frames", &template(2, false), &skeleton(2), &[], 0.0, false));
    assert!(run("fits", &template(2, false), &skeleton(2), &poses, 0.0, false));
}
