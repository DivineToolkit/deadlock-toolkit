use crate::buf::Body;
use crate::header::{BlockInfo, Header, MAX_REGION};
use crate::{FourCC, ResourceBuf, ResourceError, Result};

/// A compiled resource read in place.
#[derive(Debug, Clone)]
pub struct Resource<'a> {
    bytes: &'a [u8],
    header: Header,
    limit: u64,
}

impl<'a> Resource<'a> {
    /// Accepts what the game accepts. Every block lies inside `bytes`.
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        Self::parse_with_limit(bytes, MAX_REGION)
    }

    pub(crate) fn parse_with_limit(bytes: &'a [u8], limit: u64) -> Result<Self> {
        Ok(Self { header: Header::parse_with_limit(bytes, bytes.len(), limit)?, bytes, limit })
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
        let offset = b.offset?;
        self.bytes.get(offset..offset + b.size)
    }

    /// The first block of this kind that has bytes, as the game looks blocks up; null entries are skipped.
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
        let blocks = self.header.blocks.iter().enumerate().map(|(i, b)| match self.block(i) {
            Some(bytes) => (b.kind, Body::Bytes(bytes.to_vec())),
            None => (b.kind, Body::Null(u32::try_from(b.size).unwrap_or(u32::MAX))),
        });
        ResourceBuf::from_parts(self.version(), blocks.collect(), self.trailing().to_vec(), self.limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{null_between, only_nulls, packed, valve_file};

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
    fn a_null_entry_has_no_bytes_and_counts_for_nothing() {
        let f = null_between();
        let r = Resource::parse(&f).unwrap();
        assert_eq!(r.blocks().len(), 3);
        assert_eq!((r.block(0), r.block(1), r.block(2)), (Some(&b"red2"[..]), None, Some(&b"data!"[..])));
        assert_eq!((r.blocks()[1].kind, r.blocks()[1].size, r.blocks()[1].is_null()), (FourCC(*b"MDAT"), 200, true));
        assert_eq!((r.header().end(), r.trailing()), (85, &b""[..]));
        assert_eq!(r.find(FourCC(*b"MDAT")), None);
    }

    #[test]
    fn find_skips_null_entries_of_its_kind() {
        let mut f = null_between();
        // The null entry becomes a DATA entry in front of the real one.
        f[28..32].copy_from_slice(b"DATA");
        let r = Resource::parse(&f).unwrap();
        assert_eq!(r.find(FourCC::DATA), Some((2, &b"data!"[..])));
        assert_eq!(r.find_all(FourCC::DATA).collect::<Vec<_>>(), [(2, &b"data!"[..])]);
        assert_eq!(r.data().unwrap(), b"data!");
        let only = only_nulls();
        let r = Resource::parse(&only).unwrap();
        assert!(matches!(r.data(), Err(ResourceError::MissingBlock(FourCC::DATA))));
        assert_eq!(r.find(FourCC::DATA), None);
    }

    #[test]
    fn null_entries_round_trip() {
        for f in [null_between(), only_nulls()] {
            let buf = Resource::parse(&f).unwrap().to_buf();
            assert_eq!(buf.encode(), f);
            let mut out = Vec::new();
            buf.write_to(&mut out).unwrap();
            assert_eq!(out, f);
        }
    }

    #[test]
    fn never_panics_on_truncated_or_damaged_files() {
        let check = |bytes: &[u8]| {
            let Ok(r) = Resource::parse(bytes) else { return };
            assert!(r.header().end() <= bytes.len());
            assert!(bytes.get(r.header().end()..).is_some());
            let _ = (r.data(), r.trailing());
            for (i, b) in r.blocks().iter().enumerate() {
                assert_eq!(r.block(i).is_some(), !b.is_null());
            }
            let mut kinds: Vec<_> = r.blocks().iter().map(|b| b.kind).collect();
            kinds.dedup();
            for kind in kinds {
                assert_eq!(r.find_all(kind).count(), r.blocks().iter().enumerate().filter(|(i, b)| b.kind == kind && r.block(*i).is_some()).count());
            }
            let once = r.to_buf().encode();
            let again = Resource::parse(&once).expect("encoded output parses").to_buf().encode();
            assert_eq!(once, again);
        };
        for f in [valve_file(), null_between(), only_nulls()] {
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
}
