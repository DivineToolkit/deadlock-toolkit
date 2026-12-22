use crate::header::u32_at;
use crate::{Error, Result};

/// A sprite sheet: the sequences of frames a particle texture is cut into.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub version: u32,
    pub sequences: Vec<Sequence>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sequence {
    pub id: u32,
    /// Byte 0 is clamp; the engine's bake (`rendersystemdx11.dll` `0x180065F50`) also keeps byte 1.
    pub flags: [u8; 4],
    /// The time one pass takes: the sum of the frames' display times, not a rate.
    pub total_time: f32,
    /// The same value; changing it does nothing.
    #[deprecated(note = "it is a time, not a rate: use `total_time`")]
    pub fps: f32,
    pub frames: Vec<SheetFrame>,
}

impl Sequence {
    /// Whether the sequence stops on its last frame instead of looping.
    pub fn clamps(&self) -> bool {
        self.flags[0] != 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SheetFrame {
    pub display_time: f32,
    pub images: Vec<SheetImage>,
}

/// Rectangles as `[u0, v0, u1, v1]` in 0..1 of the texture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetImage {
    pub cropped: [f32; 4],
    pub uncropped: [f32; 4],
}

/// Slots the engine bakes a sequence into.
pub const SHEET_SLOTS: usize = 256;

impl Sheet {
    /// The sequence a particle's sequence number picks: an unknown or negative one is the first.
    pub fn sequence(&self, number: i32) -> Option<&Sequence> {
        usize::try_from(number).ok().and_then(|n| self.sequences.get(n)).or_else(|| self.sequences.first())
    }
}

/// Two frames to blend and where to take them from.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct FrameBlend {
    pub first: usize,
    pub second: usize,
    /// The weight of the second frame, 0 to 1.
    pub blend: f32,
    /// The drawn part of the quad as `[u0, v0, u1, v1]` in 0..1 of the quad: the union of both cropped rects.
    pub crop: [f32; 4],
    /// That part in each frame's cell, in texture coordinates.
    pub first_rect: [f32; 4],
    pub second_rect: [f32; 4],
}

/// A baked sequence: what the engine's sheet cache holds, with its 16-bit values.
#[derive(Debug, Clone)]
pub struct SheetSlots {
    clamps: bool,
    /// Each slot's frames at its start, and the blend it runs to.
    slots: Vec<(FrameBlend, f32)>,
}

impl SheetSlots {
    /// The frames at a phase (1.0 is one pass), as the sprite card vertex program reads the cache.
    pub fn sample(&self, phase: f32) -> FrameBlend {
        let x = (phase * SHEET_SLOTS as f32).clamp(0.0, f32::MAX);
        let x = if x.is_nan() { 0.0 } else { x };
        let whole = x.floor();
        let slot = if self.clamps { (whole as usize).min(SHEET_SLOTS - 1) } else { (whole % SHEET_SLOTS as f32) as usize };
        let (at, next) = self.slots[slot];
        FrameBlend { blend: at.blend + (next - at.blend) * (x - whole), ..at }
    }
}

/// A value as a 16-bit texel of the cache holds it.
fn unorm(v: f32) -> f32 {
    // The engine converts to an int and keeps the low 16 bits, so a value outside 0..1 wraps.
    f32::from((v * 65535.0) as i32 as u16) / 65535.0
}

/// The union of both cropped rects in the cell's own 0..1, and that union in each cell.
fn rects(a: &SheetImage, b: &SheetImage) -> [[f32; 4]; 3] {
    let size = |i: &SheetImage| [i.uncropped[2] - i.uncropped[0], i.uncropped[3] - i.uncropped[1]];
    let local = |i: &SheetImage| {
        let [w, h] = size(i);
        let (c, u) = (i.cropped, i.uncropped);
        [(c[0] - u[0]) / w, (c[1] - u[1]) / h, (c[2] - u[0]) / w, (c[3] - u[1]) / h]
    };
    let (la, lb) = (local(a), local(b));
    let union = [la[0].min(lb[0]), la[1].min(lb[1]), la[2].max(lb[2]), la[3].max(lb[3])];
    let cell = |i: &SheetImage| {
        let ([w, h], u) = (size(i), i.uncropped);
        [u[0] + union[0] * w, u[1] + union[1] * h, u[0] + union[2] * w, u[1] + union[3] * h].map(unorm)
    };
    [union.map(unorm), cell(a), cell(b)]
}

impl Sequence {
    /// The engine's bake (`rendersystemdx11.dll` `0x180065F50`, `0x180159C90`, `0x1800669D0`): frames laid on a table of
    /// 1024 steps by their display times, of which each of the 256 slots takes every fourth. `None` without frames or
    /// when a frame has no image.
    pub fn bake(&self) -> Option<SheetSlots> {
        let images: Vec<&SheetImage> = self.frames.iter().map(|f| f.images.first()).collect::<Option<_>>()?;
        let last = images.len().checked_sub(1)?;
        let clamps = self.clamps();
        // A looping pass is 1024 steps, a clamped one ends on step 1023.
        let steps: u16 = if clamps { 1023 } else { 1024 };
        let total = if self.total_time <= 0.0 { 1.0 } else { self.total_time };
        let starts: Vec<f32> = self
            .frames
            .iter()
            .scan(0.0f32, |sum, f| {
                let start = *sum / total * f32::from(steps);
                *sum += f.display_time;
                Some(start)
            })
            .collect();
        // Frames and blend at a step of the table.
        let entry = |step: usize| -> (usize, usize, f32) {
            if last == 0 {
                return (0, 0, if clamps { 1.0 } else { 0.0 });
            }
            let k = step as f32;
            let begun = starts.iter().take_while(|s| **s <= k).count();
            match begun.checked_sub(1) {
                None => (0, 1, 0.0),
                Some(i) if i < last => (i, i + 1, (k - starts[i]) / (starts[i + 1] - starts[i])),
                Some(_) if clamps => (last - 1, last, 1.0),
                Some(_) => (last, 0, (k - starts[last]) / (f32::from(steps) - starts[last] + starts[0])),
            }
        };
        let slots = (0..SHEET_SLOTS)
            .map(|slot| {
                let (first, second, blend) = entry(slot * 4);
                // The blend runs to the next slot's, or to one when that slot shows another frame.
                let next = (slot + 1 < SHEET_SLOTS || clamps).then(|| entry(if clamps { (slot * 4 + 4).min(1023) } else { slot * 4 + 4 }));
                let next = next.filter(|n| n.0 == first).map_or(1.0, |n| unorm(n.2));
                let [crop, first_rect, second_rect] = rects(images[first], images[second]);
                (FrameBlend { first, second, blend: unorm(blend), crop, first_rect, second_rect }, next)
            })
            .collect();
        Some(SheetSlots { clamps, slots })
    }
}

/// The sheet whose payload starts at `base` in the DATA block. Offsets count from their own field.
pub(crate) fn parse(data: &[u8], base: usize) -> Result<Sheet> {
    let word = |at: usize| u32_at(data, at).ok_or(Error::Sheet("runs past the DATA block"));
    let add = |a: usize, b: usize| a.checked_add(b).ok_or(Error::Sheet("runs past the DATA block"));
    let float = |at: usize| word(at).map(f32::from_bits);
    let rect = |at: usize| -> Result<[f32; 4]> { Ok([float(at)?, float(at + 4)?, float(at + 8)?, float(at + 12)?]) };
    // Every sequence, frame and image read counts against the block's size, so aliased lists cannot multiply.
    let mut budget = data.len() / 12;
    let mut take = |n: usize| -> Result<()> {
        budget = budget.checked_sub(n).ok_or(Error::Sheet("more entries than the DATA block can hold"))?;
        Ok(())
    };
    let count = word(base + 4)? as usize;
    take(count)?;
    let mut sequences = Vec::with_capacity(count);
    for s in 0..count {
        let h = add(add(base, 8)?, 32 * s)?;
        let frames_at = add(add(h, 8)?, word(add(h, 8)?)? as usize)?;
        let n = word(h + 12)? as usize;
        take(n)?;
        let mut frames = Vec::with_capacity(n);
        for f in 0..n {
            let fr = add(frames_at, 12 * f)?;
            let images_at = add(add(fr, 4)?, word(add(fr, 4)?)? as usize)?;
            let m = word(add(fr, 8)?)? as usize;
            take(m)?;
            let images = (0..m)
                .map(|i| {
                    let at = add(images_at, 32 * i)?;
                    Ok(SheetImage { cropped: rect(at)?, uncropped: rect(add(at, 16)?)? })
                })
                .collect::<Result<_>>()?;
            frames.push(SheetFrame { display_time: float(fr)?, images });
        }
        let flags = data.get(h + 4..h + 8).and_then(|b| b.try_into().ok()).ok_or(Error::Sheet("runs past the DATA block"))?;
        let total_time = float(h + 16)?;
        #[expect(deprecated, reason = "the field stays until its readers have moved")]
        sequences.push(Sequence { id: word(h)?, flags, total_time, fps: total_time, frames });
    }
    Ok(Sheet { version: word(base)?, sequences })
}

#[cfg(test)]
mod tests {
    use crate::testutil::Tex;
    use crate::{Error, Sequence, Sheet, SheetFrame, SheetImage, SheetSlots, Texture};

    fn f32s(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    // Version 1, two sequences of one frame each; the second frame has two images.
    fn payload() -> Vec<u8> {
        let mut p = Vec::new();
        p.extend_from_slice(&[1, 0, 0, 0, 2, 0, 0, 0]);
        // Sequences at 8 and 40; frames at 72 and 84; images at 96, 128, 160.
        for (s, id, frames_at, total) in [(0usize, 7u32, 72usize, 30.0f32), (1, 8, 84, 12.5)] {
            let h = 8 + 32 * s;
            p.extend_from_slice(&id.to_le_bytes());
            p.extend_from_slice(&[1, 0, 1, 0]);
            p.extend_from_slice(&((frames_at - (h + 8)) as u32).to_le_bytes());
            p.extend_from_slice(&1u32.to_le_bytes());
            p.extend_from_slice(&total.to_le_bytes());
            p.extend_from_slice(&[0; 12]);
        }
        for (fr, images_at, n) in [(72usize, 96usize, 1u32), (84, 128, 2)] {
            p.extend_from_slice(&0.5f32.to_le_bytes());
            p.extend_from_slice(&((images_at - (fr + 4)) as u32).to_le_bytes());
            p.extend_from_slice(&n.to_le_bytes());
        }
        for i in 0..3 {
            let o = i as f32 * 0.25;
            p.extend_from_slice(&f32s(&[o, o, o + 0.25, o + 0.5, 0.0, 0.0, 0.5, 1.0]));
        }
        p
    }

    #[test]
    fn sequences_frames_and_images_are_read() {
        let mut t = Tex::new(4, 1, 1, 1);
        t.extra = vec![(2, payload())];
        let f = t.file(&[0; 4]);
        let sheet = Texture::parse(&f).unwrap().sheet().unwrap().unwrap();
        assert_eq!((sheet.version, sheet.sequences.len()), (1, 2));
        let (a, b) = (&sheet.sequences[0], &sheet.sequences[1]);
        assert_eq!((a.id, a.flags, a.total_time, a.frames.len()), (7, [1, 0, 1, 0], 30.0, 1));
        #[expect(deprecated, reason = "the field stays until its readers have moved")]
        let old = a.fps;
        assert_eq!((a.clamps(), old), (true, a.total_time));
        assert_eq!((b.id, b.total_time, b.frames[0].display_time, b.frames[0].images.len()), (8, 12.5, 0.5, 2));
        assert_eq!(b.frames[0].images[1].cropped, [0.5, 0.5, 0.75, 1.0]);
        assert_eq!(a.frames[0].images[0].uncropped, [0.0, 0.0, 0.5, 1.0]);
        assert!(Texture::parse(&Tex::new(4, 1, 1, 1).file(&[0; 4])).unwrap().sheet().is_none());
    }

    #[test]
    fn a_sequence_clamps_when_the_first_flag_byte_is_set() {
        #[expect(deprecated, reason = "the field stays until its readers have moved")]
        let s = |flags| Sequence { id: 0, flags, total_time: 1.0, fps: 1.0, frames: Vec::new() };
        assert!(s([1, 0, 0, 0]).clamps());
        assert!(!s([0, 0, 1, 1]).clamps());
    }

    fn frame(display_time: f32, cropped: [f32; 4], uncropped: [f32; 4]) -> SheetFrame {
        SheetFrame { display_time, images: vec![SheetImage { cropped, uncropped }] }
    }

    /// A sequence of full-texture frames with these display times.
    #[expect(deprecated, reason = "the field stays until its readers have moved")]
    fn sequence(clamp: bool, times: &[f32]) -> Sequence {
        let total_time = times.iter().sum();
        let frames = times.iter().map(|&t| frame(t, [0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 1.0, 1.0])).collect();
        Sequence { id: 0, flags: [u8::from(clamp), 0, 0, 0], total_time, fps: total_time, frames }
    }

    /// First frame, second frame and the blend as the engine's 16-bit value.
    fn at(slots: &SheetSlots, phase: f32) -> (usize, usize, f32) {
        let s = slots.sample(phase);
        (s.first, s.second, s.blend * 65535.0)
    }

    fn assert_at(slots: &SheetSlots, phase: f32, first: usize, second: usize, blend: f32) {
        let got = at(slots, phase);
        assert!((got.0, got.1) == (first, second) && (got.2 - blend).abs() < 0.01, "phase {phase}: {got:?}, want {:?}", (first, second, blend));
    }

    // Uneven times 1, 1, 2 start the frames at table steps 0, 256 and 512; a slot reads step 4 * slot.
    #[test]
    fn a_looping_sequence_is_sampled_through_256_slots() {
        let slots = sequence(false, &[1.0, 1.0, 2.0]).bake().unwrap();
        assert_at(&slots, 0.0, 0, 1, 0.0);
        assert_at(&slots, 32.0 / 256.0, 0, 1, 32767.0);
        // Half way through a slot, half way to the next slot's blend (33791).
        assert_at(&slots, 32.5 / 256.0, 0, 1, 33279.0);
        // The next slot shows another frame, so the blend runs to one.
        assert_at(&slots, 63.0 / 256.0, 0, 1, 64511.0);
        assert_at(&slots, 63.5 / 256.0, 0, 1, 65023.0);
        assert_at(&slots, 0.5, 2, 0, 0.0);
        assert_at(&slots, 0.75, 2, 0, 32767.0);
        assert_at(&slots, 255.0 / 256.0, 2, 0, 65023.0);
        assert_at(&slots, 255.5 / 256.0, 2, 0, 65279.0);
        assert_at(&slots, 1.0 + 32.0 / 256.0, 0, 1, 32767.0);
        assert_at(&slots, -3.0, 0, 1, 0.0);
        assert_at(&slots, f32::NAN, 0, 1, 0.0);
    }

    // A clamped sequence is spread over 1023 steps: frames start at 0, 255.75 and 511.5.
    #[test]
    fn a_clamped_sequence_ends_on_its_last_frame() {
        let slots = sequence(true, &[1.0, 1.0, 2.0]).bake().unwrap();
        assert_at(&slots, 0.0, 0, 1, 0.0);
        assert_at(&slots, 64.0 / 256.0, 1, 2, 64.0);
        assert_at(&slots, 127.0 / 256.0, 1, 2, 64638.0);
        for phase in [0.5, 1.0, 5.0, f32::INFINITY] {
            assert_at(&slots, phase, 1, 2, 65535.0);
        }
    }

    #[test]
    fn a_single_frame_is_its_own_pair() {
        assert_at(&sequence(false, &[2.0]).bake().unwrap(), 0.7, 0, 0, 0.0);
        assert_at(&sequence(true, &[2.0]).bake().unwrap(), 0.7, 0, 0, 65535.0);
        assert!(sequence(true, &[]).bake().is_none());
        let mut bare = sequence(true, &[1.0]);
        bare.frames[0].images.clear();
        assert!(bare.bake().is_none());
    }

    // The engine draws the union of both cropped rects, in the quad's own 0..1 and in each frame's cell.
    #[test]
    fn rects_are_the_union_of_both_crops() {
        let mut s = sequence(false, &[1.0, 1.0]);
        s.frames[0] = frame(1.0, [0.1, 0.0, 0.4, 0.5], [0.0, 0.0, 0.5, 0.5]);
        s.frames[1] = frame(1.0, [0.55, 0.125, 0.95, 0.375], [0.5, 0.0, 1.0, 0.5]);
        let got = s.bake().unwrap().sample(0.0);
        let close = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2.0 / 65535.0);
        assert!(close(got.crop, [0.1, 0.0, 0.9, 1.0]), "{:?}", got.crop);
        assert!(close(got.first_rect, [0.05, 0.0, 0.45, 0.5]), "{:?}", got.first_rect);
        assert!(close(got.second_rect, [0.55, 0.0, 0.95, 0.5]), "{:?}", got.second_rect);
        // Held as 16-bit values, cut off rather than rounded.
        assert_eq!((got.first_rect[0], got.crop[2]), (3276.0 / 65535.0, 58981.0 / 65535.0));
        // A cell that starts outside the texture wraps, as the engine's 16-bit store does.
        s.frames[0] = frame(1.0, [-0.25, 0.0, 0.25, 0.5], [-0.25, 0.0, 0.25, 0.5]);
        s.frames[1] = s.frames[0].clone();
        assert_eq!(s.bake().unwrap().sample(0.0).first_rect[0], 49153.0 / 65535.0);
    }

    #[test]
    fn an_unknown_sequence_number_is_the_first() {
        let mut second = sequence(true, &[1.0]);
        second.id = 1;
        let sheet = Sheet { version: 8, sequences: vec![sequence(false, &[1.0]), second] };
        for (number, id) in [(0, 0), (1, 1), (2, 0), (-1, 0)] {
            assert_eq!(sheet.sequence(number).map(|s| s.id), Some(id), "{number}");
        }
        assert!(Sheet { version: 8, sequences: Vec::new() }.sequence(0).is_none());
    }

    #[test]
    fn sheets_that_point_outside_or_repeat_without_end_are_errors() {
        let mut t = Tex::new(4, 1, 1, 1);
        let mut far = payload();
        far[16] = 0xFF;
        t.extra = vec![(2, far)];
        let f = t.file(&[0; 4]);
        assert!(matches!(Texture::parse(&f).unwrap().sheet(), Some(Err(Error::Sheet(_)))));
        // A million sequences that all share one frame list.
        let mut many = payload();
        many[4..8].copy_from_slice(&1_000_000u32.to_le_bytes());
        t.extra = vec![(2, many)];
        let f = t.file(&[0; 4]);
        assert!(matches!(Texture::parse(&f).unwrap().sheet(), Some(Err(Error::Sheet(_)))));
    }
}
