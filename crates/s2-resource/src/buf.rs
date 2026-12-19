use std::borrow::Cow;
use std::io::{self, Write};

use crate::header::{HEADER_LEN, MAX_REGION, SLACK};
use crate::{rerl, FourCC, ResourceError, Result, HEADER_VERSION};

/// Each block's start and the bytes written there.
type Placed<'a> = Vec<(usize, Cow<'a, [u8]>)>;

/// An owned resource, written in Valve's layout: blocks in table order, RERL on a 4-byte
/// boundary, REDI on 8, every other block on 16, zero padding, the size field at the end of the
/// last block, then the tail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceBuf {
    version: u16,
    blocks: Vec<(FourCC, Vec<u8>)>,
    tail: Vec<u8>,
}

impl ResourceBuf {
    /// An empty resource with this resource version.
    pub fn new(version: u16) -> Self {
        Self { version, blocks: Vec::new(), tail: Vec::new() }
    }

    pub(crate) fn from_parts(version: u16, blocks: Vec<(FourCC, Vec<u8>)>, tail: Vec<u8>) -> Self {
        Self { version, blocks, tail }
    }

    pub fn version(&self) -> u16 {
        self.version
    }

    /// Index of the first block of this kind.
    pub fn find(&self, kind: FourCC) -> Option<usize> {
        self.blocks.iter().position(|b| b.0 == kind)
    }

    pub fn replace(&mut self, index: usize, bytes: impl Into<Vec<u8>>) -> Result<()> {
        let bytes = bytes.into();
        let count = self.blocks.len();
        let sizes = self.blocks.iter().enumerate().map(|(i, b)| if i == index { bytes.len() } else { b.1.len() });
        check(sizes)?;
        let slot = self.blocks.get_mut(index).ok_or(ResourceError::NoBlock { index, count })?;
        slot.1 = bytes;
        Ok(())
    }

    /// Replace the first block of this kind; returns its index.
    pub fn replace_kind(&mut self, kind: FourCC, bytes: impl Into<Vec<u8>>) -> Result<usize> {
        let index = self.find(kind).ok_or(ResourceError::MissingBlock(kind))?;
        self.replace(index, bytes)?;
        Ok(index)
    }

    /// Add a block after the others; returns its index.
    pub fn push(&mut self, kind: FourCC, bytes: impl Into<Vec<u8>>) -> Result<usize> {
        let bytes = bytes.into();
        check(self.blocks.iter().map(|b| b.1.len()).chain([bytes.len()]))?;
        self.blocks.push((kind, bytes));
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
        let (head, blocks) = self.lay_out();
        let end = blocks.last().map_or(head.len(), |(at, b)| at + b.len());
        let mut out = Vec::with_capacity(end + self.tail.len());
        out.extend_from_slice(&head);
        for (at, bytes) in &blocks {
            out.resize(*at, 0);
            out.extend_from_slice(bytes);
        }
        out.extend_from_slice(&self.tail);
        out
    }

    /// Write the same bytes as [`encode`](Self::encode); returns how many.
    pub fn write_to(&self, w: &mut impl Write) -> io::Result<u64> {
        let (head, blocks) = self.lay_out();
        w.write_all(&head)?;
        let mut done = head.len();
        for (at, bytes) in &blocks {
            w.write_all(&[0; 16][..at - done])?;
            w.write_all(bytes)?;
            done = at + bytes.len();
        }
        w.write_all(&self.tail)?;
        Ok((done + self.tail.len()) as u64)
    }

    // Header and table, then where each block goes and the bytes it gets there.
    fn lay_out(&self) -> (Vec<u8>, Placed<'_>) {
        let mut end = HEADER_LEN + 12 * self.blocks.len();
        let mut placed = Vec::with_capacity(self.blocks.len());
        for (kind, bytes) in &self.blocks {
            let at = end.next_multiple_of(kind.alignment());
            let bytes = if *kind == FourCC::RERL { rerl::place(bytes, at) } else { Cow::Borrowed(bytes.as_slice()) };
            end = at + bytes.len();
            placed.push((at, bytes));
        }
        let mut head = Vec::with_capacity(HEADER_LEN + 12 * self.blocks.len());
        head.extend_from_slice(&(end as u32).to_le_bytes());
        head.extend_from_slice(&HEADER_VERSION.to_le_bytes());
        head.extend_from_slice(&self.version.to_le_bytes());
        head.extend_from_slice(&8u32.to_le_bytes());
        head.extend_from_slice(&(self.blocks.len() as u32).to_le_bytes());
        for (i, ((kind, _), (at, bytes))) in self.blocks.iter().zip(&placed).enumerate() {
            let field = HEADER_LEN + 12 * i + 4;
            head.extend_from_slice(&kind.0);
            head.extend_from_slice(&((at - field) as u32).to_le_bytes());
            head.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        }
        (head, placed)
    }
}

// The 32-bit offset and size fields must still reach every block.
fn check(sizes: impl Iterator<Item = usize>) -> Result<()> {
    let total = sizes.fold(HEADER_LEN as u64, |t, s| t.saturating_add(s as u64).saturating_add(SLACK));
    if total > MAX_REGION {
        return Err(ResourceError::TooLarge { total, max: MAX_REGION });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rerl::{self, ExtRef};
    use crate::testutil::valve_file;
    use crate::Resource;

    fn offsets(f: &[u8]) -> Vec<(FourCC, usize, usize)> {
        Resource::parse(f).unwrap().blocks().iter().map(|b| (b.kind, b.offset, b.size)).collect()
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
        assert!(check([1 << 20, 1 << 20].into_iter()).is_ok());
        assert!(matches!(check([i32::MAX as usize - 40].into_iter()), Err(ResourceError::TooLarge { .. })));
        assert!(matches!(check([usize::MAX, usize::MAX].into_iter()), Err(ResourceError::TooLarge { total: u64::MAX, .. })));
    }
}
