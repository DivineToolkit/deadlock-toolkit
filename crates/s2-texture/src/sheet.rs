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
    /// The former name of [`Sequence::total_time`], with the same value.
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
        sequences.push(Sequence { id: word(h)?, flags, total_time, fps: total_time, frames });
    }
    Ok(Sheet { version: word(base)?, sequences })
}

#[cfg(test)]
mod tests {
    use crate::testutil::Tex;
    use crate::{Error, Sequence, Texture};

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
        assert_eq!((a.clamps(), a.fps), (true, a.total_time));
        assert_eq!((b.id, b.total_time, b.frames[0].display_time, b.frames[0].images.len()), (8, 12.5, 0.5, 2));
        assert_eq!(b.frames[0].images[1].cropped, [0.5, 0.5, 0.75, 1.0]);
        assert_eq!(a.frames[0].images[0].uncropped, [0.0, 0.0, 0.5, 1.0]);
        assert!(Texture::parse(&Tex::new(4, 1, 1, 1).file(&[0; 4])).unwrap().sheet().is_none());
    }

    #[test]
    fn a_sequence_clamps_when_the_first_flag_byte_is_set() {
        let s = |flags| Sequence { id: 0, flags, total_time: 1.0, fps: 1.0, frames: Vec::new() };
        assert!(s([1, 0, 0, 0]).clamps());
        assert!(!s([0, 0, 1, 1]).clamps());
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
