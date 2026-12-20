use crate::{Error, Flags, Format, Result};

/// Bytes of the fixed texture header at the start of the DATA block.
pub const HEADER_LEN: usize = 40;

/// The kind of an extra data entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExtraKind(pub u32);

impl ExtraKind {
    /// A 32x32 DXT5 thumbnail (the last 1,024 bytes) the game shows while the texture streams in; `replace` and `resize` rebuild it.
    pub const FALLBACK_BITS: Self = Self(1);
    pub const SHEET: Self = Self(2);
    /// Three `u16`: unused, width, height.
    pub const FILL_TO_POWER_OF_TWO: Self = Self(3);
    /// Stored sizes of compressed mips.
    pub const COMPRESSED_MIP_SIZE: Self = Self(4);
    pub const CUBEMAP_RADIANCE_SH: Self = Self(5);
}

/// One extra data entry: where its payload is in the DATA block, and its declared size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extra {
    pub kind: ExtraKind,
    pub offset: usize,
    pub size: usize,
}

/// The texture header. The DATA block stays as bytes; this is a typed view of it, and changing a field here does not change what `rebuild` writes.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    pub version: u16,
    pub flags: Flags,
    pub reflectivity: [f32; 4],
    pub width: u16,
    pub height: u16,
    pub depth: u16,
    pub format: Format,
    pub mip_count: u8,
    pub picmip0: u32,
    pub extra: Vec<Extra>,
}

pub(crate) fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

impl Header {
    /// Reads the header and the extra data table; every payload must lie inside `data`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let short = || Error::ShortHeader { len: data.len() };
        let word = |at| u16_at(data, at).ok_or_else(short);
        let dword = |at| u32_at(data, at).ok_or_else(short);
        if data.len() < HEADER_LEN {
            return Err(short());
        }
        let version = word(0)?;
        if version != 1 {
            return Err(Error::Version(version));
        }
        let mut reflectivity = [0f32; 4];
        for (i, r) in reflectivity.iter_mut().enumerate() {
            *r = f32::from_bits(dword(4 + 4 * i)?);
        }
        let count = dword(36)?;
        let mut extra = Vec::new();
        if count > 0 {
            // Offsets count from their own field, as in the resource container.
            let table = 32 + u64::from(dword(32)?);
            if table < HEADER_LEN as u64 {
                return Err(Error::ExtraOverlap { offset: table });
            }
            let end = table + 12 * u64::from(count);
            if end > data.len() as u64 {
                return Err(Error::ExtraTable { offset: table, count, len: data.len() });
            }
            for index in 0..count as usize {
                let at = table as usize + 12 * index;
                let (kind, rel, size) = (dword(at)?, dword(at + 4)?, dword(at + 8)?);
                let offset = (at + 4) as u64 + u64::from(rel);
                if offset + u64::from(size) > data.len() as u64 {
                    return Err(Error::ExtraRange { index, kind, offset, size, len: data.len() });
                }
                extra.push(Extra { kind: ExtraKind(kind), offset: offset as usize, size: size as usize });
            }
        }
        Ok(Header {
            version,
            flags: Flags(word(2)?),
            reflectivity,
            width: word(20)?,
            height: word(22)?,
            depth: word(24)?,
            format: Format(data[26]),
            mip_count: data[27],
            picmip0: dword(28)?,
            extra,
        })
    }

    /// The first extra entry of this kind.
    pub fn find(&self, kind: ExtraKind) -> Option<&Extra> {
        self.extra.iter().find(|e| e.kind == kind)
    }

    /// Faces per layer: 6 for a cube map, else 1.
    pub fn faces(&self) -> u8 {
        if self.flags.contains(Flags::CUBE) {
            6
        } else {
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Tex;

    #[test]
    fn fields_and_extra_entries_are_read() {
        let mut t = Tex::new(28, 8, 4, 2);
        t.flags = 0x0008;
        t.extra = vec![(1, vec![7; 16]), (3, vec![0, 0, 6, 0, 3, 0]), (99, b"new".to_vec())];
        t.after = vec![0; 8];
        let data = t.data();
        let h = Header::parse(&data).unwrap();
        assert_eq!((h.version, h.flags, h.width, h.height, h.depth, h.format, h.mip_count, h.picmip0), (1, Flags::NO_LOD, 8, 4, 1, Format::BGRA8888, 2, 0));
        assert_eq!(h.reflectivity, [0.5, 0.25, 0.125, 1.0]);
        let at: Vec<_> = h.extra.iter().map(|e| (e.kind.0, e.offset, e.size)).collect();
        assert_eq!(at, [(1, 76, 16), (3, 92, 6), (99, 98, 3)]);
        assert_eq!(h.find(ExtraKind::FILL_TO_POWER_OF_TWO).map(|e| e.offset), Some(92));
        assert_eq!(h.faces(), 1);
    }

    #[test]
    fn no_extra_data_needs_no_table() {
        let mut t = Tex::new(4, 2, 2, 1);
        t.after = vec![0; 8];
        assert!(Header::parse(&t.data()).unwrap().extra.is_empty());
    }

    #[test]
    fn bad_headers_are_errors() {
        let data = Tex::new(4, 2, 2, 1).data();
        assert!(matches!(Header::parse(&data[..39]), Err(Error::ShortHeader { len: 39 })));
        let mut v2 = data.clone();
        v2[0] = 2;
        assert!(matches!(Header::parse(&v2), Err(Error::Version(2))));
        let mut t = Tex::new(4, 2, 2, 1);
        t.extra = vec![(1, vec![1; 4])];
        let mut table = t.data();
        table[36] = 9;
        assert!(matches!(Header::parse(&table), Err(Error::ExtraTable { offset: 40, count: 9, .. })));
        // The table cannot start inside the 40-byte header: an offset of 0 would put it at 32.
        let mut overlap = t.data();
        overlap[32..36].fill(0);
        assert!(matches!(Header::parse(&overlap), Err(Error::ExtraOverlap { offset: 32 })));
        let mut payload = t.data();
        payload[48] = 0xF0;
        assert!(matches!(Header::parse(&payload), Err(Error::ExtraRange { index: 0, kind: 1, .. })));
    }
}
