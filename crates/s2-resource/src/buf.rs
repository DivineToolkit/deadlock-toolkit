use std::borrow::Cow;
use std::io::{self, Write};

use crate::header::{admit, HEADER_LEN, MAX_REGION};
use crate::{rerl, FourCC, ResourceError, Result, HEADER_VERSION};

/// What a table entry points at: bytes, or nothing (a null block that keeps its declared size).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Body {
    Bytes(Vec<u8>),
    Null(u32),
}

impl Body {
    fn len(&self) -> usize {
        match self {
            Self::Bytes(b) => b.len(),
            Self::Null(_) => 0,
        }
    }
}

/// Each block's start and the bytes written there; `None` for a null block.
type Placed<'a> = Vec<Option<(usize, Cow<'a, [u8]>)>>;

/// The table, the placed blocks and where the last one ends.
type Layout<'a> = (Vec<u8>, Placed<'a>, usize);

/// An owned resource, written in Valve's layout: blocks in table order, RERL on a 4-byte
/// boundary, REDI on 8, every other block on 16, zero padding, the size field at the end of the
/// last block, then the tail. Null blocks keep their table entry and take no space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceBuf {
    version: u16,
    blocks: Vec<(FourCC, Body)>,
    tail: Vec<u8>,
    // Every change is admitted against this, so the layout's 32-bit fields cannot overflow.
    limit: u64,
}

impl ResourceBuf {
    /// An empty resource with this resource version.
    pub fn new(version: u16) -> Self {
        Self::with_limit(version, MAX_REGION)
    }

    pub(crate) fn with_limit(version: u16, limit: u64) -> Self {
        Self { version, blocks: Vec::new(), tail: Vec::new(), limit }
    }

    // Only `Resource::to_buf` builds from parts, and parsing has admitted the same sizes.
    pub(crate) fn from_parts(version: u16, blocks: Vec<(FourCC, Body)>, tail: Vec<u8>, limit: u64) -> Self {
        debug_assert!(admit(limit, blocks.iter().map(|b| b.1.len())).is_ok());
        Self { version, blocks, tail, limit }
    }

    pub fn version(&self) -> u16 {
        self.version
    }

    /// Index of the first block of this kind that has bytes; null entries are skipped.
    pub fn find(&self, kind: FourCC) -> Option<usize> {
        self.blocks.iter().position(|b| b.0 == kind && matches!(b.1, Body::Bytes(_)))
    }

    /// Replace a block's bytes; a null entry becomes a real block of that size.
    pub fn replace(&mut self, index: usize, bytes: impl Into<Vec<u8>>) -> Result<()> {
        let bytes = bytes.into();
        let count = self.blocks.len();
        let sizes = self.blocks.iter().enumerate().map(|(i, b)| if i == index { bytes.len() } else { b.1.len() });
        admit(self.limit, sizes)?;
        let slot = self.blocks.get_mut(index).ok_or(ResourceError::NoBlock { index, count })?;
        slot.1 = Body::Bytes(bytes);
        Ok(())
    }

    /// Replace the first block of this kind that has bytes; returns its index.
    pub fn replace_kind(&mut self, kind: FourCC, bytes: impl Into<Vec<u8>>) -> Result<usize> {
        let index = self.find(kind).ok_or(ResourceError::MissingBlock(kind))?;
        self.replace(index, bytes)?;
        Ok(index)
    }

    /// Add a block after the others; returns its index.
    pub fn push(&mut self, kind: FourCC, bytes: impl Into<Vec<u8>>) -> Result<usize> {
        let bytes = bytes.into();
        admit(self.limit, self.blocks.iter().map(|b| b.1.len()).chain([bytes.len()]))?;
        self.blocks.push((kind, Body::Bytes(bytes)));
        Ok(self.blocks.len() - 1)
    }

    /// Remove a block; later blocks move down one index.
    pub fn remove(&mut self, index: usize) -> Result<()> {
        if index >= self.blocks.len() {
            return Err(ResourceError::NoBlock { index, count: self.blocks.len() });
        }
        self.blocks.remove(index);
        Ok(())
    }

    /// The bytes after the last block.
    pub fn set_tail(&mut self, bytes: impl Into<Vec<u8>>) {
        self.tail = bytes.into();
    }

    pub fn encode(&self) -> Vec<u8> {
        let (head, blocks, end) = self.lay_out();
        let mut out = Vec::with_capacity(end + self.tail.len());
        out.extend_from_slice(&head);
        for (at, bytes) in blocks.iter().flatten() {
            out.resize(*at, 0);
            out.extend_from_slice(bytes);
        }
        out.extend_from_slice(&self.tail);
        out
    }

    /// Write the same bytes as [`encode`](Self::encode); returns how many.
    pub fn write_to(&self, w: &mut impl Write) -> io::Result<u64> {
        let (head, blocks, _) = self.lay_out();
        w.write_all(&head)?;
        let mut done = head.len();
        for (at, bytes) in blocks.iter().flatten() {
            w.write_all(&[0; 16][..at - done])?;
            w.write_all(bytes)?;
            done = at + bytes.len();
        }
        w.write_all(&self.tail)?;
        Ok((done + self.tail.len()) as u64)
    }

    // Header and table, then where each block goes and the bytes it gets there.
    fn lay_out(&self) -> Layout<'_> {
        let mut end = HEADER_LEN + 12 * self.blocks.len();
        let mut placed = Vec::with_capacity(self.blocks.len());
        for (kind, body) in &self.blocks {
            let Body::Bytes(bytes) = body else {
                placed.push(None);
                continue;
            };
            let at = end.next_multiple_of(kind.alignment());
            let bytes = if *kind == FourCC::RERL { rerl::place(bytes, at) } else { Cow::Borrowed(bytes.as_slice()) };
            end = at + bytes.len();
            placed.push(Some((at, bytes)));
        }
        let mut head = Vec::with_capacity(HEADER_LEN + 12 * self.blocks.len());
        head.extend_from_slice(&field(end).to_le_bytes());
        head.extend_from_slice(&HEADER_VERSION.to_le_bytes());
        head.extend_from_slice(&self.version.to_le_bytes());
        head.extend_from_slice(&8u32.to_le_bytes());
        head.extend_from_slice(&field(self.blocks.len()).to_le_bytes());
        for (i, ((kind, body), slot)) in self.blocks.iter().zip(&placed).enumerate() {
            let own = HEADER_LEN + 12 * i + 4;
            let (relative, size) = match (slot, body) {
                (Some((at, bytes)), _) => (field(at - own), field(bytes.len())),
                (None, Body::Null(size)) => (0, *size),
                (None, Body::Bytes(_)) => (0, 0),
            };
            head.extend_from_slice(&kind.0);
            head.extend_from_slice(&relative.to_le_bytes());
            head.extend_from_slice(&size.to_le_bytes());
        }
        (head, placed, end)
    }
}

// Every layout number is below the admitted limit, which is below 2 GiB.
fn field(n: usize) -> u32 {
    debug_assert!(u32::try_from(n).is_ok());
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::header::SLACK;
    use crate::rerl::{self, ExtRef};
    use crate::testutil::{null_between, only_nulls, valve_file, valve_rerl};
    use crate::Resource;

    fn offsets(f: &[u8]) -> Vec<(FourCC, usize, usize)> {
        Resource::parse(f).unwrap().blocks().iter().map(|b| (b.kind, b.offset.unwrap(), b.size)).collect()
    }

    #[test]
    fn untouched_file_comes_back_byte_for_byte() {
        let f = valve_file();
        let buf = Resource::parse(&f).unwrap().to_buf();
        assert_eq!(buf.encode(), f);
        let mut out = Vec::new();
        assert_eq!(buf.write_to(&mut out).unwrap(), f.len() as u64);
        assert_eq!(out, f);
    }

    #[test]
    fn empty_resource_is_a_header() {
        assert_eq!(ResourceBuf::new(0).encode(), [16, 0, 0, 0, 12, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn blocks_go_where_valve_puts_them() {
        let mut buf = ResourceBuf::new(3);
        assert_eq!(buf.push(FourCC::RED2, *b"12345").unwrap(), 0);
        buf.push(FourCC::RERL, rerl::write(&[ExtRef::named("a.vmat")])).unwrap();
        buf.push(FourCC::REDI, *b"abc").unwrap();
        buf.push(FourCC::DATA, *b"d").unwrap();
        buf.set_tail(*b"TAIL");
        let f = buf.encode();
        // The table ends at 64: RED2 there, RERL on 4 (72), REDI on 8 (104), DATA on 16 (112).
        assert_eq!(offsets(&f), [(FourCC::RED2, 64, 5), (FourCC::RERL, 72, 31), (FourCC::REDI, 104, 3), (FourCC::DATA, 112, 1)]);
        assert_eq!((&f[..8], &f[113..]), (&[113, 0, 0, 0, 12, 0, 3, 0][..], &b"TAIL"[..]));
        assert!(f[69..72].iter().chain(&f[103..104]).chain(&f[107..112]).all(|&b| b == 0));
    }

    #[test]
    fn rerl_entries_land_on_an_8_byte_boundary() {
        let refs = [ExtRef::named("a.vmat")];
        let mut buf = ResourceBuf::new(1);
        buf.push(FourCC::RERL, rerl::write(&refs)).unwrap();
        buf.push(FourCC::RED2, *b"red2").unwrap();
        buf.push(FourCC::DATA, *b"data!").unwrap();
        buf.set_tail(*b"TAIL");
        // Table ends at 52, so the entries move to 12 and the block grows by 4: Valve's own file.
        assert_eq!(buf.encode(), valve_file());
        let f = valve_file();
        let r = Resource::parse(&f).unwrap();
        assert_eq!(rerl::read(r.block(0).unwrap()).unwrap(), refs);
    }

    #[test]
    fn replacing_moves_the_blocks_after() {
        let f = valve_file();
        let mut buf = Resource::parse(&f).unwrap().to_buf();
        buf.replace(1, vec![7; 20]).unwrap();
        assert_eq!(buf.replace_kind(FourCC::DATA, &b"x"[..]).unwrap(), 2);
        let g = buf.encode();
        assert_eq!(offsets(&g), [(FourCC::RERL, 52, 35), (FourCC::RED2, 96, 20), (FourCC::DATA, 128, 1)]);
        assert_eq!((&g[..4], &g[129..]), (&[129, 0, 0, 0][..], &b"TAIL"[..]));
    }

    #[test]
    fn missing_blocks_are_errors() {
        let mut buf = ResourceBuf::new(0);
        buf.push(FourCC::DATA, *b"d").unwrap();
        assert!(matches!(buf.replace(1, *b"x"), Err(ResourceError::NoBlock { index: 1, count: 1 })));
        assert!(matches!(buf.replace_kind(FourCC::PHYS, *b"x"), Err(ResourceError::MissingBlock(FourCC::PHYS))));
        assert!(matches!(buf.remove(1), Err(ResourceError::NoBlock { index: 1, count: 1 })));
    }

    #[test]
    fn push_and_remove_keep_table_order() {
        let f = valve_file();
        let mut buf = Resource::parse(&f).unwrap().to_buf();
        assert_eq!(buf.push(FourCC::PHYS, *b"phys").unwrap(), 3);
        buf.remove(0).unwrap();
        assert_eq!(buf.find(FourCC::PHYS), Some(2));
        let g = buf.encode();
        assert_eq!(offsets(&g), [(FourCC::RED2, 64, 4), (FourCC::DATA, 80, 5), (FourCC::PHYS, 96, 4)]);
        assert_eq!(&g[100..], b"TAIL");
    }

    #[test]
    fn blocks_past_the_32_bit_fields_are_refused() {
        assert!(admit(MAX_REGION, [1 << 20, 1 << 20].into_iter()).is_ok());
        assert!(matches!(admit(MAX_REGION, [i32::MAX as usize - 40].into_iter()), Err(ResourceError::TooLarge { .. })));
        assert!(matches!(admit(MAX_REGION, [usize::MAX, usize::MAX].into_iter()), Err(ResourceError::TooLarge { total: u64::MAX, .. })));
    }

    // What the writer needs for blocks of these sizes.
    fn need(sizes: &[usize]) -> u64 {
        HEADER_LEN as u64 + sizes.iter().map(|&s| s as u64 + SLACK).sum::<u64>()
    }

    // Parse the output back and check every header field against the bytes written.
    fn agrees(buf: &ResourceBuf, blocks: &[(FourCC, Vec<u8>)]) {
        let f = buf.encode();
        let r = Resource::parse(&f).unwrap();
        let end = r.blocks().iter().filter_map(|b| Some(b.offset? + b.size)).max().unwrap_or(16);
        assert_eq!(u32::from_le_bytes([f[0], f[1], f[2], f[3]]) as usize, end);
        assert_eq!((u32::from_le_bytes([f[8], f[9], f[10], f[11]]), u32::from_le_bytes([f[12], f[13], f[14], f[15]]) as usize), (8, blocks.len()));
        assert_eq!(r.blocks().len(), blocks.len());
        for (i, (kind, bytes)) in blocks.iter().enumerate() {
            assert_eq!(r.blocks()[i].kind, *kind);
            if *kind == FourCC::RERL {
                assert_eq!(rerl::read(r.block(i).unwrap()).unwrap(), rerl::read(bytes).unwrap());
            } else {
                assert_eq!(r.block(i), Some(&bytes[..]));
            }
        }
        let mut written = Vec::new();
        assert_eq!(buf.write_to(&mut written).unwrap(), f.len() as u64);
        assert_eq!(written, f);
    }

    #[test]
    fn every_mutator_is_accepted_at_the_limit_and_the_layout_agrees() {
        let rerl_bytes = rerl::write(&[ExtRef::named("a.vmat")]);
        let sizes = [5, rerl_bytes.len(), 7, 9];
        let mut buf = ResourceBuf::with_limit(2, need(&sizes));
        let mut blocks = vec![(FourCC::RED2, b"12345".to_vec()), (FourCC::RERL, rerl_bytes.clone()), (FourCC::DATA, b"7777777".to_vec())];
        for (kind, bytes) in &blocks {
            buf.push(*kind, bytes.clone()).unwrap();
        }
        buf.push(FourCC::PHYS, b"999999999".to_vec()).unwrap();
        blocks.push((FourCC::PHYS, b"999999999".to_vec()));
        agrees(&buf, &blocks);
        // Same sizes again: replace by index and by kind stay at the limit.
        buf.replace(0, b"abcde".to_vec()).unwrap();
        blocks[0].1 = b"abcde".to_vec();
        buf.replace_kind(FourCC::DATA, b"1234567".to_vec()).unwrap();
        blocks[2].1 = b"1234567".to_vec();
        buf.set_tail(vec![1; 100]);
        agrees(&buf, &blocks);
        buf.remove(3).unwrap();
        blocks.pop();
        agrees(&buf, &blocks);
        // The freed room takes a block of 9 again.
        buf.push(FourCC::PHYS, b"999999999".to_vec()).unwrap();
        blocks.push((FourCC::PHYS, b"999999999".to_vec()));
        agrees(&buf, &blocks);
    }

    #[test]
    fn one_byte_over_the_limit_is_refused_and_changes_nothing() {
        let mut buf = ResourceBuf::with_limit(2, need(&[4, 4]));
        buf.push(FourCC::RED2, *b"1234").unwrap();
        buf.push(FourCC::DATA, *b"abcd").unwrap();
        let before = buf.clone();
        assert!(matches!(buf.push(FourCC::PHYS, *b""), Err(ResourceError::TooLarge { .. })));
        assert!(matches!(buf.replace(0, *b"12345"), Err(ResourceError::TooLarge { .. })));
        assert!(matches!(buf.replace_kind(FourCC::DATA, *b"abcde"), Err(ResourceError::TooLarge { .. })));
        assert_eq!(buf, before);
    }

    #[test]
    fn a_parsed_file_at_the_readers_limit_can_be_edited_and_written() {
        let f = valve_file();
        let limit = need(&[35, 4, 5]);
        assert!(matches!(Resource::parse_with_limit(&f, limit - 1), Err(ResourceError::TooLarge { .. })));
        let buf = Resource::parse_with_limit(&f, limit).unwrap().to_buf();
        assert_eq!(buf.encode(), f);
        let mut same = buf.clone();
        same.replace(1, *b"red2").unwrap();
        assert!(matches!(same.replace(1, *b"red22"), Err(ResourceError::TooLarge { .. })));
    }

    #[test]
    fn null_entries_keep_their_place_and_size_and_take_no_room() {
        let f = null_between();
        let mut buf = Resource::parse(&f).unwrap().to_buf();
        assert_eq!(buf.find(FourCC(*b"MDAT")), None);
        assert!(matches!(buf.replace_kind(FourCC(*b"MDAT"), *b"x"), Err(ResourceError::MissingBlock(_))));
        // Removing a real block moves the null entry down; its size stays as stored.
        buf.remove(0).unwrap();
        let g = buf.encode();
        let r = Resource::parse(&g).unwrap();
        assert_eq!((r.blocks()[0].is_null(), r.blocks()[0].size, r.block(1)), (true, 200, Some(&b"data!"[..])));
        // Replacing the null entry makes it a real block.
        let mut buf = Resource::parse(&f).unwrap().to_buf();
        buf.replace(1, *b"now real").unwrap();
        let g = buf.encode();
        let r = Resource::parse(&g).unwrap();
        assert_eq!((r.block(1), r.find(FourCC(*b"MDAT")).map(|(i, _)| i)), (Some(&b"now real"[..]), Some(1)));
        assert_eq!(Resource::parse(&only_nulls()).unwrap().to_buf().encode(), only_nulls());
    }

    // Absolute file offset of a RERL block's entry table, read by hand from the block's first word.
    fn table_at(f: &[u8], block_at: usize) -> usize {
        block_at + u32::from_le_bytes([f[block_at], f[block_at + 1], f[block_at + 2], f[block_at + 3]]) as usize
    }

    #[test]
    fn two_rerl_blocks_round_trip_and_keep_their_tables_on_8() {
        let mut buf = ResourceBuf::new(1);
        buf.push(FourCC::RERL, rerl::write(&[ExtRef::named("a.vmat")])).unwrap();
        buf.push(FourCC::RERL, rerl::write(&[ExtRef::named("b.vmat")])).unwrap();
        buf.push(FourCC::DATA, *b"d").unwrap();
        let f = buf.encode();
        // Table ends at 52: first block there (tables at 64), second on 4 after 87 (88, tables at 96).
        assert_eq!(offsets(&f), [(FourCC::RERL, 52, 35), (FourCC::RERL, 88, 31), (FourCC::DATA, 128, 1)]);
        assert_eq!((table_at(&f, 52), table_at(&f, 88)), (64, 96));
        assert_eq!(Resource::parse(&f).unwrap().to_buf().encode(), f);
    }

    #[test]
    fn replacing_rerl_with_the_other_table_position_lands_on_8() {
        let want = [ExtRef::named("a.vmat")];
        // RERL first: it lands at 52 (4 mod 8), so a list written for 8 gets its table at 12.
        let mut buf = ResourceBuf::new(1);
        buf.push(FourCC::RERL, valve_rerl()).unwrap();
        buf.push(FourCC::RED2, *b"red2").unwrap();
        buf.push(FourCC::DATA, *b"d").unwrap();
        assert_eq!(buf.replace_kind(FourCC::RERL, rerl::write(&want)).unwrap(), 0);
        let f = buf.encode();
        assert_eq!((offsets(&f)[0].1, table_at(&f, 52)), (52, 64));
        assert_eq!(rerl::read(Resource::parse(&f).unwrap().block(0).unwrap()).unwrap(), want);
        // After an 8-byte RED2 at 48 the block lands at 56 (0 mod 8), so a list written for 12 moves to 8.
        let mut buf = ResourceBuf::new(1);
        buf.push(FourCC::RED2, *b"12345678").unwrap();
        buf.push(FourCC::RERL, rerl::write(&want)).unwrap();
        buf.replace_kind(FourCC::RERL, valve_rerl()).unwrap();
        let f = buf.encode();
        assert_eq!((offsets(&f)[1].1, table_at(&f, 56)), (56, 64));
        assert_eq!(rerl::read(Resource::parse(&f).unwrap().block(1).unwrap()).unwrap(), want);
    }

    #[test]
    fn a_zero_size_block_between_two_blocks_is_stable() {
        let mut buf = ResourceBuf::new(1);
        buf.push(FourCC::RED2, *b"red2").unwrap();
        buf.push(FourCC::PHYS, Vec::new()).unwrap();
        buf.push(FourCC::DATA, *b"data!").unwrap();
        let f = buf.encode();
        let r = Resource::parse(&f).unwrap();
        assert_eq!(r.block(1), Some(&[][..]));
        assert_eq!(r.to_buf().encode(), f);
        assert_eq!(Resource::parse(&r.to_buf().encode()).unwrap().to_buf().encode(), f);
    }

    #[test]
    fn redi_first_after_the_table_sits_on_8() {
        let mut buf = ResourceBuf::new(1);
        buf.push(FourCC::REDI, *b"abc").unwrap();
        let f = buf.encode();
        // Table 16..28, so REDI goes to 32; its offset field at 20 holds 32 - 20.
        assert_eq!(&f[16..20], b"REDI");
        assert_eq!(&f[20..24], &12u32.to_le_bytes());
        assert_eq!(&f[24..28], &3u32.to_le_bytes());
        assert!(f[28..32].iter().all(|&b| b == 0));
        assert_eq!(&f[32..], b"abc");
        assert_eq!(&f[..4], &35u32.to_le_bytes());
    }
}
