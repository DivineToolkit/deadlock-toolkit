use crate::header::{BlockInfo, Header};
use crate::{FourCC, ResourceBuf, ResourceError, Result};

/// A compiled resource read in place.
#[derive(Debug, Clone)]
pub struct Resource<'a> {
    bytes: &'a [u8],
    header: Header,
}

impl<'a> Resource<'a> {
    /// Accepts what the game accepts. Every block lies inside `bytes`.
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        Ok(Self { header: Header::parse(bytes, bytes.len())?, bytes })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The resource version, checked by each type's loader.
    pub fn version(&self) -> u16 {
        self.header.version
    }

    pub fn blocks(&self) -> &[BlockInfo] {
        &self.header.blocks
    }

    pub fn block(&self, index: usize) -> Option<&'a [u8]> {
        let b = self.header.blocks.get(index)?;
        self.bytes.get(b.offset..b.offset + b.size)
    }

    /// The first block of this kind, as the game looks blocks up.
    pub fn find(&self, kind: FourCC) -> Option<(usize, &'a [u8])> {
        self.find_all(kind).next()
    }

    pub fn find_all(&self, kind: FourCC) -> impl Iterator<Item = (usize, &'a [u8])> + '_ {
        let blocks = self.header.blocks.iter().enumerate();
        blocks.filter(move |(_, b)| b.kind == kind).filter_map(|(i, _)| Some((i, self.block(i)?)))
    }

    pub fn data(&self) -> Result<&'a [u8]> {
        self.find(FourCC::DATA).map(|(_, b)| b).ok_or(ResourceError::MissingBlock(FourCC::DATA))
    }

    /// Bytes after the table and the last block: pixel data in a texture, audio in a sound.
    pub fn trailing(&self) -> &'a [u8] {
        self.bytes.get(self.header.end()..).unwrap_or_default()
    }

    /// An owned copy to edit and write back.
    pub fn to_buf(&self) -> ResourceBuf {
        let blocks = (0..self.header.blocks.len()).map(|i| (self.header.blocks[i].kind, self.block(i).unwrap_or_default().to_vec()));
        ResourceBuf::from_parts(self.version(), blocks.collect(), self.trailing().to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{packed, valve_file};

    #[test]
    fn reads_blocks_and_tail() {
        let f = valve_file();
        let r = Resource::parse(&f).unwrap();
        assert_eq!(r.version(), 1);
        assert_eq!(r.blocks().len(), 3);
        assert_eq!((r.block(1), r.block(2), r.block(3)), (Some(&b"red2"[..]), Some(&b"data!"[..]), None));
        assert_eq!(r.find(FourCC::RED2), Some((1, &b"red2"[..])));
        assert_eq!(r.data().unwrap(), b"data!");
        assert_eq!(r.trailing(), b"TAIL");
    }

    #[test]
    fn first_match_wins_and_unknown_kinds_are_kept() {
        let f = packed(&[(b"DATA", b"one"), (b"NEW!", b"?"), (b"DATA", b"two")]);
        let r = Resource::parse(&f).unwrap();
        assert_eq!(r.data().unwrap(), b"one");
        assert_eq!(r.find_all(FourCC::DATA).collect::<Vec<_>>(), [(0, &b"one"[..]), (2, &b"two"[..])]);
        assert_eq!(r.find(FourCC(*b"NEW!")), Some((1, &b"?"[..])));
        assert_eq!(r.trailing(), b"");
    }

    #[test]
    fn no_data_block_is_an_error_only_when_asked() {
        let f = packed(&[(b"RED2", b"x")]);
        let r = Resource::parse(&f).unwrap();
        assert!(matches!(r.data(), Err(ResourceError::MissingBlock(FourCC::DATA))));
    }

    #[test]
    fn never_panics_on_truncated_or_damaged_files() {
        let f = valve_file();
        let check = |bytes: &[u8]| {
            if let Ok(r) = Resource::parse(bytes) {
                for i in 0..r.blocks().len() {
                    assert!(r.block(i).is_some());
                }
                let _ = (r.data(), r.trailing(), r.to_buf().encode());
            }
        };
        for n in 0..f.len() {
            check(&f[..n]);
        }
        for at in 0..f.len() {
            for v in [0x00, 0x7F, 0x80, 0xFF] {
                let mut g = f.clone();
                g[at] = v;
                check(&g);
            }
        }
    }
}
