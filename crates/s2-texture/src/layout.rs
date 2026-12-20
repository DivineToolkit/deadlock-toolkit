use crate::header::u32_at;
use crate::{Error, ExtraKind, Flags, Header, Result};

/// Most mips a texture can have: a 65535-pixel side halves to 1 in 15 steps.
pub const MAX_MIPS: u8 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Compression {
    None,
    Lz4,
    Zstd,
}

/// Where one mip is and how it is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level {
    pub mip: u8,
    pub width: u16,
    pub height: u16,
    /// Slices at this mip: array count x volume depth.
    pub depth: u32,
    /// Layers with pixels: slices times faces.
    pub layers: u32,
    pub face_bytes: usize,
    /// The whole mip, decompressed.
    pub raw_bytes: usize,
    /// Start of the mip in the pixel data, and its bytes there.
    pub offset: usize,
    pub stored_bytes: usize,
    pub compression: Compression,
}

/// The compressed mip table: `method`, and one `u32` stored size per mip from mip 0 at `sizes_at` in the DATA block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MipTable {
    pub method: u32,
    pub sizes_at: usize,
}

/// The mips, from mip 0 (the largest, stored last).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub levels: Vec<Level>,
    /// Pixel bytes no mip uses: before the smallest mip when raw, after the largest when compressed.
    pub slack: usize,
    pub table: Option<MipTable>,
}

// LZ4 turns one input byte into at most 255 output bytes.
const LZ4_RATIO: u64 = 255;

fn mip_table(h: &Header, data: &[u8]) -> Result<Option<MipTable>> {
    let Some(e) = h.find(ExtraKind::COMPRESSED_MIP_SIZE) else { return Ok(None) };
    let word = |at: usize| u32_at(data, at).ok_or(Error::MipTable("runs past the DATA block"));
    let (method, rel, count) = (word(e.offset)?, word(e.offset + 4)?, word(e.offset + 8)?);
    // Any other codec means no table: every mip is raw, as the game reads it.
    if method != 1 && method != 2 {
        return Ok(None);
    }
    if count != u32::from(h.mip_count) {
        return Err(Error::MipTable("its mip count differs from the header's"));
    }
    // The sizes count from the offset's own field.
    let sizes_at = e.offset + 4 + rel as usize;
    word(sizes_at + 4 * count as usize - 4)?;
    Ok(Some(MipTable { method, sizes_at }))
}

/// The mip layout for a header, given `have` bytes of pixel data after the DATA block.
pub(crate) fn compute(h: &Header, data: &[u8], have: usize) -> Result<Layout> {
    if h.format.is_inline() {
        return Ok(Layout { levels: Vec::new(), slack: 0, table: None });
    }
    let (volume, array) = (h.flags.contains(Flags::VOLUME), h.flags.contains(Flags::ARRAY));
    // The depth field is ignored without the array or volume flag.
    let depth_field = if array || volume { h.depth } else { 1 };
    for (what, v) in [("width", h.width), ("height", h.height), ("depth", depth_field), ("mip count", u16::from(h.mip_count))] {
        if v == 0 {
            return Err(Error::Zero { what });
        }
    }
    // More mips than the sides allow is read as is, as the game does.
    if h.mip_count > MAX_MIPS {
        return Err(Error::MipCount(h.mip_count));
    }
    let table = mip_table(h, data)?;
    let mut levels = Vec::with_capacity(usize::from(h.mip_count));
    let mut need = 0u64;
    for mip in 0..h.mip_count {
        let (width, height) = ((h.width >> mip).max(1), (h.height >> mip).max(1));
        let depth = if array { u32::from(h.depth) } else { 1 } * if volume { u32::from((h.depth >> mip).max(1)) } else { 1 };
        let face = h.format.face_bytes(width, height).ok_or(Error::Format(h.format))?;
        let too_big = Error::Layout { need: u64::MAX, have };
        let layers = depth.checked_mul(u32::from(h.faces())).ok_or(too_big)?;
        let raw = face.checked_mul(u64::from(layers)).ok_or(Error::Layout { need: u64::MAX, have })?;
        let stored = match table {
            None => raw,
            Some(t) => {
                let s = u64::from(u32_at(data, t.sizes_at + 4 * usize::from(mip)).unwrap_or(0));
                if s == 0 || s > raw {
                    return Err(Error::MipTable("a stored size is 0 or larger than the mip"));
                }
                if s < raw && (t.method == 0 || (t.method == 1 && raw > s * LZ4_RATIO + 64)) {
                    return Err(Error::MipTable("a stored size does not fit its method"));
                }
                s
            }
        };
        let compression = match table {
            Some(t) if stored < raw && t.method == 1 => Compression::Lz4,
            Some(t) if stored < raw && t.method == 2 => Compression::Zstd,
            _ => Compression::None,
        };
        need = need.checked_add(stored).ok_or(Error::Layout { need: u64::MAX, have })?;
        let size = |n: u64| usize::try_from(n).map_err(|_| Error::Layout { need: n, have });
        levels.push(Level {
            mip,
            width,
            height,
            depth,
            layers,
            face_bytes: size(face)?,
            raw_bytes: size(raw)?,
            offset: 0,
            stored_bytes: size(stored)?,
            compression,
        });
    }
    if need > have as u64 {
        return Err(Error::Layout { need, have });
    }
    let slack = have - need as usize;
    // Smallest mip first; raw mips end where the file ends.
    let mut at = if table.is_some() { 0 } else { slack };
    for level in levels.iter_mut().rev() {
        level.offset = at;
        at += level.stored_bytes;
    }
    Ok(Layout { levels, slack, table })
}
