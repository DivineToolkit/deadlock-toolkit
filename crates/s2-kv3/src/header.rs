//! The fixed header after the magic and format id: 13 dwords in v4, 25 in v5.

#![expect(dead_code, reason = "the reader and writer arrive in the next tasks")]

use crate::error::{Error, Result};
use crate::types::{Guid, Version};

pub(crate) const MAGIC_BASE: u32 = 0x4B56_3300;
pub(crate) const TRAILER: u32 = 0xFFEE_DD00;

// Dword indices, named after what the saver stores there.
pub(crate) const METHOD: usize = 0;
pub(crate) const DICT_FRAME: usize = 1;
pub(crate) const B1: usize = 2;
pub(crate) const B4: usize = 3;
pub(crate) const B8: usize = 4;
pub(crate) const TYPES: usize = 5;
pub(crate) const OBJECTS_ARRAYS: usize = 6;
pub(crate) const UNC_TOTAL: usize = 7;
pub(crate) const COMP_TOTAL: usize = 8;
pub(crate) const BLOB_COUNT: usize = 9;
pub(crate) const BLOB_TOTAL: usize = 10;
pub(crate) const B2: usize = 11;
pub(crate) const CHUNK_LIST: usize = 12;
pub(crate) const UNC1: usize = 13;
pub(crate) const COMP1: usize = 14;
pub(crate) const UNC2: usize = 15;
pub(crate) const COMP2: usize = 16;
pub(crate) const MAIN_B1: usize = 17;
pub(crate) const MAIN_B2: usize = 18;
pub(crate) const MAIN_B4: usize = 19;
pub(crate) const MAIN_B8: usize = 20;
pub(crate) const NODES: usize = 21;
pub(crate) const OBJECTS: usize = 22;
pub(crate) const MAIN_ARRAYS: usize = 23;
pub(crate) const MAIN_SLOTS: usize = 24;

impl Version {
    pub(crate) fn number(self) -> u32 {
        match self {
            Version::V4 => 4,
            Version::V5 => 5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Raw {
    pub(crate) version: Version,
    pub(crate) format: Guid,
    pub(crate) h: [u32; 25],
}

impl Raw {
    pub(crate) fn new(version: Version, format: Guid) -> Self {
        Raw { version, format, h: [0; 25] }
    }

    pub(crate) fn words(version: Version) -> usize {
        match version {
            Version::V4 => 13,
            Version::V5 => 25,
        }
    }

    /// Bytes before the first buffer: magic, format id, header dwords.
    pub(crate) fn len(version: Version) -> usize {
        20 + 4 * Self::words(version)
    }

    pub(crate) fn parse(block: &[u8]) -> Result<Raw> {
        let magic = u32_at(block, 0).ok_or(Error::Truncated { len: block.len(), need: 4 })?;
        let version = match magic {
            m if m == MAGIC_BASE | 4 => Version::V4,
            m if m == MAGIC_BASE | 5 => Version::V5,
            m if m & 0xFFFF_FF00 == MAGIC_BASE || m == 0x0356_4B56 => return Err(Error::UnsupportedVersion(m)),
            m => return Err(Error::BadMagic(m)),
        };
        let need = Self::len(version);
        let head = block.get(..need).ok_or(Error::Truncated { len: block.len(), need })?;
        let mut format = [0u8; 16];
        format.copy_from_slice(&head[4..20]);
        let mut raw = Raw::new(version, Guid(format));
        for (i, w) in raw.h.iter_mut().take(Self::words(version)).enumerate() {
            *w = u32_at(head, 20 + 4 * i).unwrap_or(0);
        }
        Ok(raw)
    }

    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&(MAGIC_BASE | self.version.number()).to_le_bytes());
        out.extend_from_slice(&self.format.0);
        for w in &self.h[..Self::words(self.version)] {
            out.extend_from_slice(&w.to_le_bytes());
        }
    }

    pub(crate) fn dict(&self) -> u16 {
        self.h[DICT_FRAME] as u16
    }

    pub(crate) fn frame(&self) -> u16 {
        (self.h[DICT_FRAME] >> 16) as u16
    }

    pub(crate) fn get(&self, i: usize) -> usize {
        self.h[i] as usize
    }
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magics() {
        let mut v5 = vec![5, 0x33, 0x56, 0x4B];
        v5.resize(120, 0);
        assert_eq!(Raw::parse(&v5).unwrap().version, Version::V5);
        assert!(matches!(Raw::parse(&v5[..119]), Err(Error::Truncated { len: 119, need: 120 })));
        let mut v4 = v5.clone();
        v4[0] = 4;
        assert_eq!(Raw::parse(&v4[..72]).unwrap().version, Version::V4);
        v4[0] = 3;
        assert!(matches!(Raw::parse(&v4), Err(Error::UnsupportedVersion(0x4B56_3303))));
        assert!(matches!(Raw::parse(b"VKV\x03"), Err(Error::UnsupportedVersion(0x0356_4B56))));
        assert!(matches!(Raw::parse(b"PK\x03\x04"), Err(Error::BadMagic(0x0403_4B50))));
        assert!(matches!(Raw::parse(b"\x05"), Err(Error::Truncated { len: 1, need: 4 })));
    }

    #[test]
    fn write_then_parse() {
        let mut raw = Raw::new(Version::V5, Guid::GENERIC);
        for (i, w) in raw.h.iter_mut().enumerate() {
            *w = i as u32 * 3 + 1;
        }
        let mut out = Vec::new();
        raw.write(&mut out);
        assert_eq!(out.len(), 120);
        assert_eq!(Raw::parse(&out).unwrap(), raw);
        assert_eq!((raw.dict(), raw.frame()), (4, 0));
    }
}
