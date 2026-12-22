//! Pose decoding and sampling with the arithmetic of `animationsystem.dll`.
//! Frame decode: `sub_180399180` (whole pose) and `sub_180398F90` (one track); sampling: `sub_18007B9F0`,
//! `sub_18039ABC0` and `sub_18039A850` (build 27334807).

use crate::clip::{Clip, Range, Track};
use crate::transform::Transform;
use crate::{Error, Result};

// Smallest-three rotation: 15-bit magnitudes mapped onto -1/sqrt(2) ..= 1/sqrt(2).
const ROT_SCALE: f32 = f32::from_bits(0x3835_065D);
const ROT_OFFSET: f32 = f32::from_bits(0xBF35_04F3);

// The approximated slerp's polynomial (zero-length result falls back to identity).
const K_A0: f32 = f32::from_bits(0x4063_9CE0);
const K_A1: f32 = f32::from_bits(0x3FB7_B44E);
const K_A2: f32 = f32::from_bits(0x404F_B15B);
const K_A3: f32 = f32::from_bits(0x3F8B_923A);
const K_B0: f32 = f32::from_bits(0x3E5C_D035);
const K_B1: f32 = f32::from_bits(0x3F87_B4F6);
const K_B2: f32 = f32::from_bits(0x3F59_1761);

// A fraction this close to a frame samples the frame alone.
const SNAP: f32 = f32::from_bits(0x38D1_B717);

/// A stored rotation: bit 15 of the first two words names the dropped largest component (x, y, z, w), the low
/// 15 bits of all three words carry the others; the dropped one is `sqrt(1 - sum of squares)`.
pub fn decode_rotation(words: [u16; 3]) -> [f32; 4] {
    let v = words.map(|w| f32::from(w & 0x7fff) * ROT_SCALE + ROT_OFFSET);
    let sq = v.map(|x| x * x);
    let d = (1.0 - (sq[0] + sq[1] + sq[2])).sqrt();
    match (words[0] & 0x8000 != 0, words[1] & 0x8000 != 0) {
        (false, false) => [d, v[0], v[1], v[2]],
        (false, true) => [v[0], d, v[1], v[2]],
        (true, false) => [v[0], v[1], d, v[2]],
        (true, true) => [v[0], v[1], v[2], d],
    }
}

/// A stored translation or scale word: `word / 65535 * length + start`, each step rounded to `f32`.
pub fn decode_value(word: u16, range: Range) -> f32 {
    f32::from(word) / 65535.0 * range.length + range.start
}

/// The frame a percentage falls on and how far towards the next frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameTime {
    /// The frame at or before the time.
    pub frame: u32,
    /// How far towards the next frame, 0 to below 1.
    pub fraction: f32,
}

/// The engine's blend of two poses of one bone: translation and scale linearly, rotation by an approximated
/// slerp along the shorter arc, renormalised.
pub fn blend(a: &Transform, b: &Transform, t: f32) -> Transform {
    let (qa, qb) = (a.rotation, b.rotation);
    let dot = (qb[0] * qa[0] + qb[1] * qa[1]) + (qb[2] * qa[2] + qb[3] * qa[3]);
    let d = dot.abs();
    let k_a = ((K_A0 - d * K_A1) * d - K_A2) * d + K_A3;
    let k_b = (d * K_B0 - K_B1) * d + K_B2;
    let h = t - 0.5;
    let mut ot = (k_a * (h * h) + k_b) * ((h * t) * (t - 1.0)) + t;
    let rest = 1.0 - ot;
    // Not above zero, NaN included, takes the other arc.
    if dot.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        ot = -ot;
    }
    let q = [0, 1, 2, 3].map(|i| qb[i] * ot + qa[i] * rest);
    let len = ((q[0] * q[0] + q[1] * q[1]) + (q[2] * q[2] + q[3] * q[3])).sqrt();
    let rotation = if len == 0.0 { [0.0, 0.0, 0.0, 1.0] } else { q.map(|x| x / len) };
    let lerp = |x: f32, y: f32| (y - x) * t + x;
    Transform { translation: [0, 1, 2].map(|i| lerp(a.translation[i], b.translation[i])), scale: lerp(a.scale, b.scale), rotation }
}

/// Reads one track's channels at word `at` of the pose data; `None` if the data ends first.
fn read_track(data: &[u8], at: u64, t: &Track) -> Option<(Transform, u64)> {
    let mut at = at;
    let mut word = || -> Option<u16> {
        let i = usize::try_from(at.checked_mul(2)?).ok()?;
        let b = data.get(i..i.checked_add(2)?)?;
        at += 1;
        Some(u16::from_le_bytes([b[0], b[1]]))
    };
    let rotation = if t.rotation_static { t.constant_rotation } else { decode_rotation([word()?, word()?, word()?]) };
    let translation = if t.translation_static {
        [t.translation[0].start, t.translation[1].start, t.translation[2].start]
    } else {
        let w = [word()?, word()?, word()?];
        [0, 1, 2].map(|i| decode_value(w[i], t.translation[i]))
    };
    let scale = if t.scale_static { t.scale.start } else { decode_value(word()?, t.scale) };
    Some((Transform { translation, scale, rotation }, at))
}

impl Clip {
    fn frame_start(&self, frame: u32) -> Result<u64> {
        if frame >= self.frame_count {
            return Err(Error::Frame { frame, frames: self.frame_count });
        }
        match self.offsets.get(frame as usize) {
            Some(&o) => Ok(u64::from(o)),
            None => Err(Error::NoOffset { frame, offsets: self.offsets.len() }),
        }
    }

    /// Every track's local transform at a frame, read track after track from the frame's offset as the
    /// engine samples a whole pose.
    pub fn frame(&self, frame: u32) -> Result<Vec<Transform>> {
        let mut at = self.frame_start(frame)?;
        let mut out = Vec::with_capacity(self.tracks.len());
        for (i, t) in self.tracks.iter().enumerate() {
            let (x, next) = read_track(&self.pose_data, at, t).ok_or(Error::Truncated { track: i, frame })?;
            out.push(x);
            at = next;
        }
        Ok(out)
    }

    /// One track's local transform at a frame, read at the frame's offset plus the track's read offset as the
    /// engine samples a single bone.
    pub fn track_frame(&self, track: usize, frame: u32) -> Result<Transform> {
        let t = self.tracks.get(track).ok_or(Error::Track { track, tracks: self.tracks.len() })?;
        let start = self.frame_start(frame)?;
        let at = start.checked_add_signed(i64::from(t.read_offset)).ok_or(Error::Truncated { track, frame })?;
        read_track(&self.pose_data, at, t).map(|(x, _)| x).ok_or(Error::Truncated { track, frame })
    }

    /// The frame and fraction for a percentage through the clip: 0 and 1 are the first and last frames, other
    /// values keep their fractional part (a negative one counts from 1) and scale by the frame count less one.
    pub fn frame_time(&self, percent: f32) -> FrameTime {
        let last = self.frame_count.wrapping_sub(1);
        if percent == 0.0 {
            return FrameTime { frame: 0, fraction: 0.0 };
        }
        if percent == 1.0 {
            return FrameTime { frame: last, fraction: 0.0 };
        }
        let mut p = percent.fract();
        if p < 0.0 {
            p = 1.0 - p;
        }
        let x = last as i32 as f32 * p;
        let whole = x.trunc();
        let mut fraction = x - whole;
        if fraction.abs() <= SNAP {
            fraction = 0.0;
        }
        // A truncation the engine cannot represent gives its integer indefinite, past any frame.
        let frame = if (-2_147_483_648.0..2_147_483_648.0).contains(&whole) { whole as i32 as u32 } else { 0x8000_0000 };
        FrameTime { frame, fraction }
    }

    /// Every track's local transform at a percentage through the clip, blended between the two frames around it.
    pub fn sample(&self, percent: f32) -> Result<Vec<Transform>> {
        if self.unread_counts()[2] != 0 {
            return Err(Error::Unsupported("sampling with a model-space sampling chain"));
        }
        let ft = self.frame_time(percent);
        let a = self.frame(ft.frame).map_err(|e| self.past_end(e, percent))?;
        if ft.fraction == 0.0 {
            return Ok(a);
        }
        let b = self.frame(self.next(ft)).map_err(|e| self.past_end(e, percent))?;
        Ok(a.iter().zip(&b).map(|(a, b)| blend(a, b, ft.fraction)).collect())
    }

    /// One track's local transform at a percentage through the clip.
    pub fn sample_track(&self, track: usize, percent: f32) -> Result<Transform> {
        let ft = self.frame_time(percent);
        let a = self.track_frame(track, ft.frame).map_err(|e| self.past_end(e, percent))?;
        if ft.fraction == 0.0 {
            return Ok(a);
        }
        let b = self.track_frame(track, self.next(ft)).map_err(|e| self.past_end(e, percent))?;
        Ok(blend(&a, &b, ft.fraction))
    }

    fn next(&self, ft: FrameTime) -> u32 {
        if ft.fraction <= 0.0 {
            ft.frame
        } else {
            ft.frame.wrapping_add(1)
        }
    }

    fn past_end(&self, e: Error, percent: f32) -> Error {
        match e {
            Error::Frame { .. } => Error::Percent(percent),
            e => e,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{clip_value, file};

    fn reference(words: [u16; 3]) -> [f64; 4] {
        let v: Vec<f64> = words.iter().map(|w| f64::from(w & 0x7fff) * (2f64.sqrt() / 32767.0) - std::f64::consts::FRAC_1_SQRT_2).collect();
        let d = (1.0 - v.iter().map(|x| x * x).sum::<f64>()).sqrt();
        let dropped = usize::from(words[0] >> 15) * 2 + usize::from(words[1] >> 15);
        let mut out = [0.0; 4];
        let mut k = 0;
        for (i, slot) in out.iter_mut().enumerate() {
            if i == dropped {
                *slot = d;
            } else {
                *slot = v[k];
                k += 1;
            }
        }
        out
    }

    #[test]
    fn a_rotation_rebuilds_the_dropped_component_where_the_flags_say() {
        for flags in [(0u16, 0u16), (0, 0x8000), (0x8000, 0), (0x8000, 0x8000)] {
            let words = [flags.0 | 10_000, flags.1 | 20_000, 0x8000 | 15_000];
            let q = decode_rotation(words);
            let r = reference(words);
            for i in 0..4 {
                assert!((f64::from(q[i]) - r[i]).abs() < 1e-6, "{words:x?}: {q:?} against {r:?}");
            }
        }
        // The third word's top bit is masked off.
        assert_eq!(decode_rotation([10_000, 20_000, 0x8000 | 15_000]), decode_rotation([10_000, 20_000, 15_000]));
        let id = decode_rotation([0x8000 | 16384, 0x8000 | 16384, 16384]);
        assert!(id[..3].iter().all(|x| x.abs() < 3e-5) && (id[3] - 1.0).abs() < 1e-6, "{id:?}");
    }

    #[test]
    fn a_value_spans_its_range() {
        let r = Range { start: -2.0, length: 8.0 };
        assert_eq!((decode_value(0, r), decode_value(65535, r)), (-2.0, 6.0));
        assert_eq!(decode_value(32768, r), 32768.0f32 / 65535.0 * 8.0 - 2.0);
    }

    #[test]
    fn a_frame_reads_track_after_track_and_a_track_at_its_offset() {
        let words: Vec<u16> = (0..14).map(|i| 1000 * (i + 1)).collect();
        let c = Clip::parse(&file(&clip_value(&words, 2))).unwrap();
        let f1 = c.frame(1).unwrap();
        assert_eq!(f1[0], c.tracks()[0].constant());
        assert_eq!(f1[1].rotation, decode_rotation([8000, 9000, 10000]));
        assert_eq!(f1[1].translation, [0.0, 1.0, 2.0]);
        let r = c.tracks()[2].translation;
        assert_eq!(f1[2].translation, [decode_value(11000, r[0]), decode_value(12000, r[1]), decode_value(13000, r[2])]);
        assert_eq!(f1[2].scale, decode_value(14000, c.tracks()[2].scale));
        for (t, x) in f1.iter().enumerate() {
            assert_eq!(c.track_frame(t, 1).unwrap(), *x);
        }
        assert!(matches!(c.frame(2), Err(Error::Frame { frame: 2, frames: 2 })));
        assert!(matches!(c.track_frame(3, 0), Err(Error::Track { track: 3, tracks: 3 })));
        let short = Clip::parse(&file(&clip_value(&words[..9], 2))).unwrap();
        assert!(matches!(short.frame(1), Err(Error::Truncated { track: 1, frame: 1 })));
        assert!(matches!(short.track_frame(2, 1), Err(Error::Truncated { track: 2, frame: 1 })));
        assert_eq!(short.track_frame(2, 0).unwrap(), short.frame(0).unwrap()[2]);
    }

    #[test]
    fn a_percentage_names_a_frame_and_a_fraction() {
        let words: Vec<u16> = (0..21).map(|i| 3000 * i).collect();
        let c = Clip::parse(&file(&clip_value(&words, 3))).unwrap();
        let ft = |p| c.frame_time(p);
        assert_eq!(ft(0.0), FrameTime { frame: 0, fraction: 0.0 });
        assert_eq!(ft(1.0), FrameTime { frame: 2, fraction: 0.0 });
        assert_eq!(ft(0.5), FrameTime { frame: 1, fraction: 0.0 });
        assert_eq!(ft(0.25), FrameTime { frame: 0, fraction: 0.5 });
        assert_eq!(ft(1.25), FrameTime { frame: 0, fraction: 0.5 });
        assert_eq!(ft(0.50002), FrameTime { frame: 1, fraction: 0.0 }, "within 1e-4 of a frame");
        assert_eq!(ft(-0.25), FrameTime { frame: 2, fraction: 0.5 }, "a negative fraction counts from 1");
        assert!(matches!(c.sample(-0.25), Err(Error::Percent(_))));
        assert!(matches!(c.sample(f32::NAN), Err(Error::Percent(_))));
        assert_eq!(c.sample(0.5).unwrap(), c.frame(1).unwrap());
        let mid = c.sample(0.25).unwrap();
        let (a, b) = (c.frame(0).unwrap(), c.frame(1).unwrap());
        assert_eq!(mid[2], blend(&a[2], &b[2], 0.5));
        assert_eq!(c.sample_track(2, 0.25).unwrap(), mid[2]);
    }

    #[test]
    fn a_blend_moves_along_the_shorter_arc() {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let a = Transform { translation: [0.0, 0.0, 0.0], scale: 1.0, rotation: [0.0, 0.0, 0.0, 1.0] };
        let b = Transform { translation: [2.0, 4.0, 6.0], scale: 3.0, rotation: [0.0, 0.0, h, h] };
        assert_eq!(blend(&a, &b, 0.0), a);
        let m = blend(&a, &b, 0.5);
        assert_eq!((m.translation, m.scale), ([1.0, 2.0, 3.0], 2.0));
        let want = (std::f64::consts::PI / 8.0).sin();
        assert!((f64::from(m.rotation[2]) - want).abs() < 1e-4, "{m:?}");
        // The same rotation stored negated takes the same arc.
        let neg = Transform { rotation: [0.0, 0.0, -h, -h], ..b };
        assert_eq!(blend(&a, &neg, 0.5).rotation, m.rotation);
        let zero = Transform { rotation: [0.0; 4], ..a };
        assert_eq!(blend(&zero, &zero, 0.5).rotation, [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn hostile_clips_decode_without_panic() {
        let words: Vec<u16> = (0..14).map(|i| 4000 * i).collect();
        let f = file(&clip_value(&words, 2));
        let mut g = f.clone();
        for i in 0..g.len() {
            for x in [0x01, 0x80, 0xff] {
                g[i] ^= x;
                if let Ok(c) = Clip::parse(&g) {
                    for frame in [0, 1, 2, u32::MAX] {
                        let _ = c.frame(frame);
                        for t in 0..4 {
                            let _ = c.track_frame(t, frame);
                        }
                    }
                    for p in [0.0, 0.3, 1.0, -0.7, 7.5, f32::INFINITY, f32::NAN] {
                        let _ = c.sample(p);
                        let _ = c.sample_track(2, p);
                    }
                }
                g[i] ^= x;
            }
        }
    }
}
