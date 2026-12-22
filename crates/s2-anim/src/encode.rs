//! Pose encoding as `resourcecompiler.dll` compiles a clip (`CResourceCompilerNmClip::TransferAndCompressAnimationData`,
//! `sub_180192DD0`; rotation encoder `sub_18018F570`, the same as `animationsystem.dll` `sub_180455340`).

use crate::clip::{Range, Track};
use crate::decode::decode_rotation;
use crate::transform::Transform;
use crate::{Error, Result};

const ROT_OFFSET: f32 = f32::from_bits(0xBF35_04F3);
const ROT_SCALE: f32 = f32::from_bits(0x46B5_0389);
// A channel moving less than this (min to max) is static: `0x38D1B717`.
const FLAT: f32 = f32::from_bits(0x38D1_B717);
// Rotations within this many degrees of frame 0 make a static channel.
const STILL_DEGREES: f32 = f32::from_bits(0x3C23_D70A);
/// Range length the compiler writes for a static or flat channel.
pub const FLAT_LENGTH: f32 = f32::from_bits(0x3DCC_CCCD);
/// How far a rotation's length may be from 1: the compiler stops with "unnormalized rotation" past it.
pub const UNIT_TOLERANCE: f32 = 1e-6;

// `cvttss2si`: truncation, 0x80000000 when out of range or NaN; the word keeps the low 16 bits.
fn truncate(x: f32) -> u16 {
    if x.is_nan() || !(-2_147_483_648.0..2_147_483_648.0).contains(&x) {
        0
    } else {
        x as i32 as u16
    }
}

/// The component the compiler drops: the largest absolute value, the earliest on a tie (0 x, 1 y, 2 z, 3 w).
pub fn largest_component(q: [f32; 4]) -> usize {
    let mut best = 0;
    for i in 1..4 {
        // Strictly greater, so NaN never wins and ties keep the earlier one.
        if q[i].abs() > q[best].abs() {
            best = i;
        }
    }
    best
}

/// The component a stored rotation dropped, from the flag bits of its first two words.
pub fn dropped_component(words: [u16; 3]) -> usize {
    usize::from(words[0] >> 15) * 2 + usize::from(words[1] >> 15)
}

/// A unit quaternion as the compiler stores it: drop the largest component, negate the rest when it is negative,
/// store `roundf((c + 1/sqrt(2)) * 23169.768)` ORed into the flag bits (at most 32767 for a unit quaternion).
pub fn encode_rotation(q: [f32; 4]) -> [u16; 3] {
    encode_rotation_dropping(q, largest_component(q))
}

/// [`encode_rotation`] with the dropped component given (`dropped & 3`); the compiler's arithmetic otherwise.
pub fn encode_rotation_dropping(q: [f32; 4], dropped: usize) -> [u16; 3] {
    let dropped = dropped & 3;
    let sign = if 0.0 > q[dropped] { -1.0 } else { 1.0 };
    let word = |c: f32| truncate((((c * sign) - ROT_OFFSET) * ROT_SCALE).round());
    let mut rest = [0usize; 3];
    for (k, i) in (0..4).filter(|&i| i != dropped).enumerate() {
        rest[k] = i;
    }
    let flags: [u16; 2] = [if dropped >= 2 { 0x8000 } else { 0 }, if dropped & 1 == 1 { 0x8000 } else { 0 }];
    [flags[0] | word(q[rest[0]]), flags[1] | word(q[rest[1]]), word(q[rest[2]])]
}

/// A translation or scale value in its range: `(int)(((x - start) / length) * 65535 + 0.5)`, low 16 bits.
pub fn encode_value(x: f32, range: Range) -> u16 {
    truncate(((x - range.start) / range.length) * 65535.0 + 0.5)
}

// The word before truncation, to tell whether it fits.
fn value_word(x: f32, range: Range) -> f32 {
    (((x - range.start) / range.length) * 65535.0 + 0.5).trunc()
}

/// The compiler's angle between two rotations, degrees (`sub_181265220`): `2 asin(min(1, |xyz of a * conj(b)|))`,
/// with `b` negated when the dot of `conj(b)` and `a` is negative.
pub fn rotation_difference(a: [f32; 4], b: [f32; 4]) -> f32 {
    let mut c = [-b[0], -b[1], -b[2], b[3]];
    let p = [c[0] * a[0], c[1] * a[1], c[2] * a[2], c[3] * a[3]];
    if ((p[2] + p[3]) + (p[0] + p[1])).is_sign_negative() {
        c = c.map(|x| -x);
    }
    let [b0, b1, b2, b3] = c;
    let [a0, a1, a2, a3] = a;
    let x = (a2 * -b1) + ((a3 * b0 + a0 * b3) + a1 * b2);
    let y = (a2 * b0) + ((a3 * b1 + a0 * -b2) + a1 * b3);
    let z = (a2 * b3) + ((a3 * b2 + a0 * b1) + a1 * -b0);
    let len = ((x * x + y * y) + z * z).sqrt();
    // `minss 1.0, len` gives len when it is NaN.
    let s = if len.is_nan() { len } else { len.min(1.0) };
    let h = s.asin();
    (h + h) * f32::from_bits(0x4265_2EE0)
}

// The compiler's test, with its sum order.
fn is_unit(q: [f32; 4]) -> bool {
    let [x2, y2, z2, w2] = q.map(|c| c * c);
    (((x2 + y2) + (z2 + w2)).sqrt() - 1.0).abs() < UNIT_TOLERANCE
}

/// Checks a pose sequence: at least one frame, `tracks` transforms in every frame, finite numbers and unit rotations.
pub fn check_frames(frames: &[Vec<Transform>], tracks: usize) -> Result<()> {
    if frames.is_empty() {
        return Err(Error::Pose { frame: 0, track: 0, reason: "a clip needs at least one frame" });
    }
    if frames.len() > u32::MAX as usize {
        return Err(Error::TooLarge { what: "frames", len: frames.len() as u64, max: u64::from(u32::MAX) });
    }
    for (f, pose) in frames.iter().enumerate() {
        if pose.len() != tracks {
            return Err(Error::Count { what: "transforms in a frame", len: pose.len(), other: "the skeleton", expected: tracks });
        }
        for (t, x) in pose.iter().enumerate() {
            let bad = |reason| Error::Pose { frame: f, track: t, reason };
            if !x.to_floats().iter().all(|v| v.is_finite()) {
                return Err(bad("a number is not finite"));
            }
            if !is_unit(x.rotation) {
                return Err(bad("the rotation is not unit length"));
            }
        }
    }
    Ok(())
}

// Every frame must hold `n` transforms.
fn check_widths(frames: &[Vec<Transform>], n: usize, other: &'static str) -> Result<()> {
    match frames.iter().find(|f| f.len() != n) {
        Some(f) => Err(Error::Count { what: "transforms in a frame", len: f.len(), other, expected: n }),
        None => Ok(()),
    }
}

// The words of one frame; offsets count the words of all in a `u32`.
fn frame_words(tracks: &[Track], frames: usize) -> Result<usize> {
    let words = tracks.iter().map(Track::words).sum();
    let len = (words as u64).saturating_mul(frames as u64);
    if len > u64::from(u32::MAX) {
        return Err(Error::TooLarge { what: "pose words", len, max: u64::from(u32::MAX) });
    }
    Ok(words)
}

// Smallest and largest value, as the compiler keeps them (`fminf`, `fmaxf`).
fn span(values: impl Iterator<Item = f32>) -> (f32, f32) {
    let mut lo_hi: Option<(f32, f32)> = None;
    for v in values {
        lo_hi = Some(match lo_hi {
            None => (v, v),
            Some((lo, hi)) => (lo.min(v), hi.max(v)),
        });
    }
    lo_hi.unwrap_or((0.0, 0.0))
}

/// Per-track settings chosen as the compiler chooses them: a rotation within 0.01 degrees of frame 0 in every frame
/// is static (constant = frame 0); translation and scale are static when they move less than 1e-4 (start = frame 0,
/// length 0.1), else start at the smallest value with length largest minus smallest (0.1 for an axis that moves less).
/// Read offsets are the running sums. Frames of different widths, or that [`check_frames`] refuses, are an error.
pub fn compress(frames: &[Vec<Transform>]) -> Result<Vec<Track>> {
    let tracks = frames.first().map_or(0, Vec::len);
    check_widths(frames, tracks, "the first frame")?;
    check_frames(frames, tracks)?;
    Ok(settings(frames))
}

// `compress` for frames that passed `check_frames`.
pub(crate) fn settings(frames: &[Vec<Transform>]) -> Vec<Track> {
    let tracks = frames.first().map_or(0, Vec::len);
    let mut out = Vec::with_capacity(tracks);
    let mut offset = 0i32;
    for t in 0..tracks {
        let at = |f: &Vec<Transform>| f[t];
        let first = at(&frames[0]);
        let rotation_static = frames.iter().all(|f| rotation_difference(first.rotation, at(f).rotation) <= STILL_DEGREES);
        let axes = [0, 1, 2].map(|i| span(frames.iter().map(|f| at(f).translation[i])));
        let moves = |(lo, hi): (f32, f32)| (hi - lo).abs() > FLAT;
        let translation_static = !axes.iter().any(|&a| moves(a));
        let translation = [0, 1, 2].map(|i| {
            let (lo, hi) = axes[i];
            if translation_static {
                Range { start: first.translation[i], length: FLAT_LENGTH }
            } else if moves(axes[i]) {
                Range { start: lo, length: hi - lo }
            } else {
                Range { start: lo, length: FLAT_LENGTH }
            }
        });
        let s = span(frames.iter().map(|f| at(f).scale));
        let scale_static = !moves(s);
        let scale = if scale_static { Range { start: first.scale, length: FLAT_LENGTH } } else { Range { start: s.0, length: s.1 - s.0 } };
        let track = Track {
            translation,
            scale,
            read_offset: offset,
            constant_rotation: if rotation_static { first.rotation } else { [0.0, 0.0, 0.0, 1.0] },
            rotation_static,
            translation_static,
            scale_static,
        };
        offset = offset.saturating_add(track.words() as i32);
        out.push(track);
    }
    out
}

/// Checks settings against poses: every frame as wide as the first, one setting per track, finite ranges, non-zero
/// lengths where animated, a unit constant for a static rotation, read offsets the running sums, every animated value
/// inside its range, and every value of a static channel at its constant within what the compiler calls static
/// (0.01 degrees, 1e-4), so no motion is lost.
pub fn check_tracks(frames: &[Vec<Transform>], tracks: &[Track]) -> Result<()> {
    let n = frames.first().map_or(0, Vec::len);
    if tracks.len() != n {
        return Err(Error::Count { what: "tracks", len: tracks.len(), other: "transforms in a frame", expected: n });
    }
    check_widths(frames, n, "the first frame")?;
    let mut offset: i64 = 0;
    for (t, k) in tracks.iter().enumerate() {
        let bad = |frame, reason| Error::Pose { frame, track: t, reason };
        if i64::from(k.read_offset) != offset {
            return Err(bad(0, "the read offset is not the running sum of words"));
        }
        offset += k.words() as i64;
        let ranges = [k.translation[0], k.translation[1], k.translation[2], k.scale];
        if !ranges.iter().all(|r| r.start.is_finite() && r.length.is_finite()) || !k.constant_rotation.iter().all(|c| c.is_finite()) {
            return Err(bad(0, "a range or the constant rotation is not finite"));
        }
        if k.rotation_static && !is_unit(k.constant_rotation) {
            return Err(bad(0, "the constant rotation is not unit length"));
        }
        let fits = |x: f32, r: Range| r.length != 0.0 && (0.0..=65535.0).contains(&value_word(x, r));
        for (f, pose) in frames.iter().enumerate() {
            let x = pose[t];
            let turn = rotation_difference(k.constant_rotation, x.rotation);
            let still = |x: f32, r: Range| (x - r.start).abs() <= FLAT;
            if k.rotation_static && (turn.is_nan() || turn > STILL_DEGREES) {
                return Err(bad(f, "the rotation moves but the channel is static"));
            }
            if k.translation_static && !(0..3).all(|i| still(x.translation[i], k.translation[i])) {
                return Err(bad(f, "the translation moves but the channel is static"));
            }
            if k.scale_static && !still(x.scale, k.scale) {
                return Err(bad(f, "the scale moves but the channel is static"));
            }
            if !k.translation_static && !(0..3).all(|i| fits(x.translation[i], k.translation[i])) {
                return Err(bad(f, "a translation lies outside its range"));
            }
            if !k.scale_static && !fits(x.scale, k.scale) {
                return Err(bad(f, "a scale lies outside its range"));
            }
        }
    }
    frame_words(tracks, frames.len()).map(drop)
}

/// Encodes every frame back to back (rotation, translation, scale per animated channel, track after track).
/// `keep(frame, track)` may give the words a rotation had before: they are kept when they decode to exactly the
/// rotation given, so an unchanged sample keeps its bytes. Returns the pose data and the frame offsets; a frame
/// without one transform per track, or more words than a `u32` offset counts, is an error. Nothing else is checked: pass
/// the poses through [`check_frames`] and [`check_tracks`] first, or a value outside its range wraps to a wrong word.
pub fn encode_frames(frames: &[Vec<Transform>], tracks: &[Track], keep: impl Fn(usize, usize) -> Option<[u16; 3]>) -> Result<(Vec<u8>, Vec<u32>)> {
    check_widths(frames, tracks.len(), "the settings")?;
    let words = frame_words(tracks, frames.len())?;
    let mut data = Vec::with_capacity(words * frames.len() * 2);
    let mut offsets = Vec::with_capacity(frames.len());
    for (f, pose) in frames.iter().enumerate() {
        offsets.push((f * words) as u32);
        for (t, (k, x)) in tracks.iter().zip(pose).enumerate() {
            let mut push = |w: u16| data.extend_from_slice(&w.to_le_bytes());
            if !k.rotation_static {
                let mine = encode_rotation(x.rotation);
                let w = match keep(f, t) {
                    Some(old) if old != mine && decode_rotation(old).map(f32::to_bits) == x.rotation.map(f32::to_bits) => old,
                    _ => mine,
                };
                w.into_iter().for_each(&mut push);
            }
            if !k.translation_static {
                (0..3).for_each(|i| push(encode_value(x.translation[i], k.translation[i])));
            }
            if !k.scale_static {
                push(encode_value(x.scale, k.scale));
            }
        }
    }
    Ok((data, offsets))
}

/// The additive pose of `pose` over `reference`, as the engine adds it back (`sub_18043A540`: rotation
/// `reference * delta`, translation and scale `reference + delta`): rotation `conj(reference) * pose`,
/// translation and scale the differences, so an unscaled bone stores scale 0.
pub fn additive_delta(reference: &Transform, pose: &Transform) -> Transform {
    let r = reference.rotation;
    let q = crate::transform::qmul([-r[0], -r[1], -r[2], r[3]], pose.rotation);
    let len = (q.iter().map(|c| c * c).sum::<f32>()).sqrt();
    Transform {
        translation: [0, 1, 2].map(|i| pose.translation[i] - reference.translation[i]),
        scale: pose.scale - reference.scale,
        rotation: if len > 0.0 { q.map(|c| c / len) } else { [0.0, 0.0, 0.0, 1.0] },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::decode_value;

    #[test]
    fn a_rotation_round_trips_through_the_decoder() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        for q in [[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, h, h], [0.6, -0.8, 0.0, 0.0], [-0.1, 0.2, -0.9, 0.3756328]] {
            let w = encode_rotation(q);
            let back = decode_rotation(w);
            let dot: f32 = (0..4).map(|i| q[i] * back[i]).sum();
            assert!(dot.abs() > 0.99999, "{q:?} -> {w:x?} -> {back:?}");
        }
        // Identity drops w (both flags); 0 maps to (1/sqrt(2)) * 23169.768 = 16383.5 less a little: 16383.
        assert_eq!(encode_rotation([0.0, 0.0, 0.0, 1.0]), [0x8000 | 16383, 0x8000 | 16383, 16383]);
        // A negative largest component negates the others.
        assert_eq!(encode_rotation([0.0, 0.0, 0.0, -1.0]), encode_rotation([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(dropped_component(encode_rotation([0.6, -0.8, 0.0, 0.0])), 1);
    }

    #[test]
    fn ties_keep_the_earlier_component_and_a_forced_choice_is_honoured() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert_eq!(largest_component([0.0, 0.0, h, h]), 2);
        // A NaN first component is never beaten: comparisons with NaN are false.
        assert_eq!(largest_component([f32::NAN, 0.5, 0.0, 0.0]), 0);
        // At an exact tie the kept component reaches 32766.998: the flag bit is never touched.
        assert_eq!(encode_rotation([0.0, 0.0, h, h]), [0x8000 | 16383, 16383, 32767]);
        let w = encode_rotation_dropping([0.0, 0.0, h, h], 3);
        assert_eq!(dropped_component(w), 3);
        assert_eq!(decode_rotation(w)[3], decode_rotation(w)[3].abs());
    }

    #[test]
    fn values_quantise_with_the_compilers_rounding() {
        let r = Range { start: -2.0, length: 8.0 };
        assert_eq!((encode_value(-2.0, r), encode_value(6.0, r)), (0, 65535));
        for w in [0u16, 1, 1000, 32767, 32768, 65534, 65535] {
            assert_eq!(encode_value(decode_value(w, r), r), w);
        }
        assert_eq!(encode_value(f32::NAN, r), 0);
    }

    #[test]
    fn the_compiler_angle_is_in_degrees() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let id = [0.0, 0.0, 0.0, 1.0];
        assert_eq!(rotation_difference(id, id), 0.0);
        assert!((rotation_difference(id, [0.0, 0.0, h, h]) - 90.0).abs() < 1e-3);
        assert!((rotation_difference(id, [0.0, 0.0, -h, -h]) - 90.0).abs() < 1e-3);
        assert!(rotation_difference(id, [0.0, 0.0, 0.0, -1.0]).abs() < 1e-6);
    }

    fn pose(z: f32, angle: f32, scale: f32) -> Vec<Transform> {
        let (s, c) = (angle / 2.0).sin_cos();
        vec![Transform::IDENTITY, Transform { translation: [1.0, 2.0, z], scale, rotation: [0.0, 0.0, s, c] }]
    }

    #[test]
    fn settings_follow_the_compilers_rules() {
        let frames = vec![pose(0.0, 0.0, 1.0), pose(5.0, 0.5, 1.0), pose(2.0, 0.00001, 1.0)];
        check_frames(&frames, 2).unwrap();
        let t = compress(&frames).unwrap();
        assert!(t[0].rotation_static && t[0].translation_static && t[0].scale_static);
        assert_eq!(t[0].translation[0], Range { start: 0.0, length: FLAT_LENGTH });
        let m = &t[1];
        assert!(!m.rotation_static && !m.translation_static && m.scale_static);
        assert_eq!(m.constant_rotation, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(m.translation[0], Range { start: 1.0, length: FLAT_LENGTH });
        assert_eq!(m.translation[2], Range { start: 0.0, length: 5.0 });
        assert_eq!((m.read_offset, m.words()), (0, 6));
        check_tracks(&frames, &t).unwrap();
        let (data, offsets) = encode_frames(&frames, &t, |_, _| None).unwrap();
        assert_eq!((data.len(), offsets), (36, vec![0, 6, 12]));
        // A rotation within 0.01 degrees of frame 0 is static.
        let still = vec![pose(0.0, 0.0001, 1.0), pose(0.0, 0.0001 + 1e-4, 1.0)];
        assert!(compress(&still).unwrap()[1].rotation_static);
    }

    #[test]
    fn kept_words_win_only_when_they_decode_exactly() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        // Stored with z dropped though w came out larger after quantisation.
        let old = encode_rotation_dropping([0.001, 0.0, h, h], 2);
        let q = decode_rotation(old);
        let frames = vec![vec![Transform { rotation: q, ..Transform::IDENTITY }], vec![Transform::IDENTITY]];
        let t = compress(&frames).unwrap();
        let (data, _) = encode_frames(&frames, &t, |f, _| (f == 0).then_some(old)).unwrap();
        assert_eq!(data[..6], old.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>()[..]);
        let (fresh, _) = encode_frames(&frames, &t, |_, _| None).unwrap();
        assert_eq!(fresh[..6], encode_rotation(q).iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>()[..]);
    }

    #[test]
    fn bad_poses_and_settings_are_errors() {
        let ok = vec![pose(0.0, 0.0, 1.0)];
        assert!(check_frames(&[], 2).is_err());
        assert!(check_frames(&ok, 3).is_err());
        for bad in [f32::NAN, f32::INFINITY] {
            let mut p = ok.clone();
            p[0][1].translation[0] = bad;
            assert!(matches!(check_frames(&p, 2), Err(Error::Pose { frame: 0, track: 1, .. })));
        }
        let mut p = ok.clone();
        p[0][1].rotation = [0.0, 0.0, 0.0, 1.1];
        assert!(check_frames(&p, 2).is_err());
        let frames = vec![pose(0.0, 0.0, 1.0), pose(5.0, 0.5, 1.0)];
        let mut t = compress(&frames).unwrap();
        t[1].translation[2].length = 1.0;
        assert!(check_tracks(&frames, &t).is_err(), "5 lies outside 0..1");
        let mut t = compress(&frames).unwrap();
        t[1].read_offset = 3;
        assert!(check_tracks(&frames, &t).is_err());
        assert!(check_tracks(&frames, &compress(&frames).unwrap()[..1]).is_err());
    }

    #[test]
    fn unit_length_is_judged_in_the_compilers_sum_order() {
        // An ulp from the limit: summed left to right, both would be judged the other way.
        let check = |bits: [u32; 4]| check_frames(&[vec![Transform { rotation: bits.map(f32::from_bits), ..Transform::IDENTITY }]], 1);
        check([0x3f2f_f8ba, 0x3f07_592a, 0xbefe_f54f, 0xba55_d691]).unwrap();
        assert!(check([0x3f43_e3dc, 0xbece_159a, 0xbe80_fa85, 0x3ede_9735]).is_err());
    }

    #[test]
    fn ragged_frames_are_an_error_everywhere() {
        let even = vec![pose(0.0, 0.0, 1.0), pose(5.0, 0.5, 1.0)];
        let tracks = compress(&even).unwrap();
        let wide = [even[0].clone(), even[0].clone()].concat();
        for (odd, len) in [(even[1][..1].to_vec(), 1), (Vec::new(), 0), (wide, 4)] {
            let ragged = vec![even[0].clone(), odd];
            let is_count = |e: Error| matches!(e, Error::Count { len: l, expected: 2, .. } if l == len);
            assert!(is_count(compress(&ragged).unwrap_err()));
            assert!(is_count(check_tracks(&ragged, &tracks).unwrap_err()));
            assert!(is_count(encode_frames(&ragged, &tracks, |_, _| None).unwrap_err()));
        }
        assert!(compress(&[]).is_err());
        assert!(compress(&[vec![Transform { scale: f32::NAN, ..Transform::IDENTITY }]]).is_err());
    }

    #[test]
    fn a_static_channel_whose_poses_move_is_an_error() {
        let frames = vec![pose(0.0, 0.0, 1.0), pose(5.0, 0.5, 2.0)];
        let good = compress(&frames).unwrap();
        check_tracks(&frames, &good).unwrap();
        // The channel's words go, so the running sums still hold: this is the last track.
        let stills: [fn(&mut Track); 3] = [|t| t.rotation_static = true, |t| t.translation_static = true, |t| t.scale_static = true];
        for still in stills {
            let mut t = good.clone();
            still(&mut t[1]);
            assert!(matches!(check_tracks(&frames, &t), Err(Error::Pose { frame: 1, track: 1, .. })), "{t:?}");
        }
        // Within the compiler's own limits a static channel stands.
        let near = vec![pose(0.0, 0.0, 1.0), pose(1e-4, 0.0001, 1.0 + 9e-5)];
        let t = compress(&near).unwrap();
        assert!(t[1].rotation_static && t[1].translation_static && t[1].scale_static);
        check_tracks(&near, &t).unwrap();
    }

    #[test]
    fn a_static_channel_holds_still_within_1e_4() {
        let tracks = compress(&[pose(0.0, 0.0, 1.0)]).unwrap();
        for (z, scale, still) in [(9e-5, 1.0, true), (0.0, 1.00009, true), (2e-4, 1.0, false), (0.0, 1.0002, false)] {
            assert_eq!(check_tracks(&[pose(0.0, 0.0, 1.0), pose(z, 0.0, scale)], &tracks).is_ok(), still, "{z} {scale}");
        }
    }

    #[test]
    fn a_static_rotation_must_be_a_rotation() {
        let frames = [pose(0.0, 0.5, 1.0)];
        let good = compress(&frames).unwrap();
        let q = good[1].constant_rotation;
        for bad in [[0.0; 4], q.map(|c| c * 0.5), q.map(|c| c * 1.00001)] {
            let mut t = good.clone();
            t[1].constant_rotation = bad;
            assert!(matches!(check_tracks(&frames, &t), Err(Error::Pose { track: 1, .. })), "{bad:?}");
        }
        // The constant of an animated rotation is not played.
        let frames = [pose(0.0, 0.0, 1.0), pose(0.0, 0.5, 1.0)];
        let mut t = compress(&frames).unwrap();
        t[1].constant_rotation = [0.0; 4];
        check_tracks(&frames, &t).unwrap();
    }

    #[test]
    fn more_words_than_an_offset_counts_are_an_error() {
        // One still track and one with a moving translation: 3 words a frame.
        let tracks = compress(&[pose(0.0, 0.0, 1.0), pose(5.0, 0.0, 1.0)]).unwrap();
        assert_eq!(frame_words(&tracks, 0x5555_5555).unwrap(), 3);
        assert!(matches!(frame_words(&tracks, 0x5555_5556), Err(Error::TooLarge { len: 0x1_0000_0002, .. })));
        assert!(frame_words(&tracks, usize::MAX).is_err());
        assert_eq!(frame_words(&tracks[..1], usize::MAX).unwrap(), 0);
    }

    #[test]
    fn an_additive_pose_stores_differences_and_scale_zero() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let r = Transform { translation: [1.0, 2.0, 3.0], scale: 1.0, rotation: [0.0, 0.0, h, h] };
        let d = additive_delta(&r, &r);
        assert_eq!((d.translation, d.scale), ([0.0; 3], 0.0));
        assert!((d.rotation[3] - 1.0).abs() < 1e-6);
        let p = Transform { translation: [2.0, 2.0, 3.0], scale: 1.0, rotation: [0.0, 0.0, 1.0, 0.0] };
        let d = additive_delta(&r, &p);
        let back = crate::transform::qmul(r.rotation, d.rotation);
        assert!((0..4).all(|i| (back[i] - p.rotation[i]).abs() < 1e-6), "{back:?}");
    }
}
