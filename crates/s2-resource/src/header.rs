use crate::{FourCC, ResourceError, Result, HEADER_VERSION};

/// Size field, header version, resource version, table offset, block count.
pub(crate) const HEADER_LEN: usize = 16;
const ENTRY_LEN: usize = 12;
/// What the writer may add to a block: its table entry, alignment, a moved RERL entry table.
pub(crate) const SLACK: u64 = 12 + 15 + 4;
/// Offsets are signed 32-bit fields, so the header, table and blocks stay below 2 GiB.
pub(crate) const MAX_REGION: u64 = i32::MAX as u64;

/// Where a block's bytes are in the file; `offset` is `None` for a null block, `size` as declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockInfo {
    pub kind: FourCC,
    pub offset: Option<usize>,
    pub size: usize,
}

impl BlockInfo {
    /// A zero offset is a null block in the game: no bytes, whatever size is declared.
    pub fn is_null(&self) -> bool {
        self.offset.is_none()
    }
}

/// The header and block table of a resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// The size field. In Valve's files it is where the last block ends, before any tail.
    pub size: u32,
    pub version: u16,
    pub blocks: Vec<BlockInfo>,
    table_end: usize,
}

impl Header {
    /// Read the header and block table from `head`, the first bytes of a file of `len` bytes.
    /// Every block is checked against `len`; nothing after the table is read.
    pub fn parse(head: &[u8], len: usize) -> Result<Self> {
        Self::parse_with_limit(head, len, MAX_REGION)
    }

    /// [`parse`](Self::parse) with the largest region the writer may be asked for set by the caller.
    pub(crate) fn parse_with_limit(head: &[u8], len: usize, limit: u64) -> Result<Self> {
        let len = len.max(head.len());
        let word = |at: usize| head.get(at..at + 4).map(|b| [b[0], b[1], b[2], b[3]]);
        let (Some(size), Some(versions), Some(table_offset), Some(count)) = (word(0), word(4), word(8), word(12)) else {
            return Err(ResourceError::TooShort { len: head.len(), need: HEADER_LEN as u64 });
        };
        let header_version = u16::from_le_bytes([versions[0], versions[1]]);
        if header_version != HEADER_VERSION {
            return Err(ResourceError::HeaderVersion(header_version));
        }
        let size = u32::from_le_bytes(size);
        if size as usize > len {
            return Err(ResourceError::DeclaredSize { declared: size, len });
        }
        // The table offset counts from its own field at 8.
        let table = 8 + i64::from(i32::from_le_bytes(table_offset));
        let count = i32::from_le_bytes(count);
        let table_end = table + ENTRY_LEN as i64 * i64::from(count);
        if count < 0 || table < 0 || table_end > len as i64 {
            return Err(ResourceError::BlockTable { offset: table, count, len });
        }
        if table_end > head.len() as i64 {
            return Err(ResourceError::TooShort { len: head.len(), need: table_end as u64 });
        }
        let mut blocks = Vec::with_capacity(count as usize);
        let mut total = 0u64;
        for (index, entry) in head[table as usize..table_end as usize].as_chunks::<ENTRY_LEN>().0.iter().enumerate() {
            let kind = FourCC([entry[0], entry[1], entry[2], entry[3]]);
            let field = table as usize + ENTRY_LEN * index + 4;
            let relative = i32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
            let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
            if relative == 0 {
                blocks.push(BlockInfo { kind, offset: None, size: size as usize });
                continue;
            }
            let offset = field as i64 + i64::from(relative);
            if offset < 0 || offset + i64::from(size) > len as i64 {
                return Err(ResourceError::BlockRange { index, kind, offset, size, len });
            }
            total += u64::from(size);
            blocks.push(BlockInfo { kind, offset: Some(offset as usize), size: size as usize });
        }
        // Blocks that overlap too much would grow without bound when copied out.
        if total > len as u64 {
            return Err(ResourceError::Overlap { total, len });
        }
        admit(limit, blocks.iter().map(|b| if b.is_null() { 0 } else { b.size }))?;
        Ok(Self { size, version: u16::from_le_bytes([versions[2], versions[3]]), blocks, table_end: table_end as usize })
    }

    /// Where the table and the blocks end; the tail starts here.
    pub fn end(&self) -> usize {
        self.blocks.iter().filter_map(|b| Some(b.offset? + b.size)).fold(self.table_end, usize::max)
    }
}

/// The one size check: the header, a table entry and the writer's padding for each block must fit in `limit`.
/// Reading, `to_buf` and every edit of a `ResourceBuf` go through it, so the layout's 32-bit fields cannot overflow.
pub(crate) fn admit(limit: u64, sizes: impl Iterator<Item = usize>) -> Result<()> {
    let total = sizes.fold(HEADER_LEN as u64, |t, s| t.saturating_add(s as u64).saturating_add(SLACK));
    if total > limit {
        return Err(ResourceError::TooLarge { total, max: limit });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{packed, put, valve_file};

    fn parse(f: &[u8]) -> Result<Header> {
        Header::parse(f, f.len())
    }

    #[test]
    fn reads_the_header_and_table() {
        let h = parse(&valve_file()).unwrap();
        assert_eq!((h.size, h.version, h.end()), (117, 1, 117));
        let at: Vec<_> = h.blocks.iter().map(|b| (b.kind, b.offset, b.size)).collect();
        assert_eq!(at, [(FourCC::RERL, Some(52), 35), (FourCC::RED2, Some(96), 4), (FourCC::DATA, Some(112), 5)]);
    }

    #[test]
    fn reads_only_the_table() {
        let f = valve_file();
        assert_eq!(Header::parse(&f[..52], f.len()).unwrap(), parse(&f).unwrap());
        assert!(matches!(Header::parse(&f[..16], f.len()), Err(ResourceError::TooShort { len: 16, need: 52 })));
    }

    #[test]
    fn needs_sixteen_bytes_and_version_12() {
        assert!(matches!(parse(&[0; 15]), Err(ResourceError::TooShort { len: 15, need: 16 })));
        let mut f = valve_file();
        f[4] = 13;
        assert!(matches!(parse(&f), Err(ResourceError::HeaderVersion(13))));
    }

    #[test]
    fn declared_size_is_only_an_upper_bound() {
        let mut f = valve_file();
        for size in [0, 117, 121] {
            put(&mut f, 0, size);
            assert_eq!(parse(&f).unwrap().size, size);
        }
        put(&mut f, 0, 122);
        assert!(matches!(parse(&f), Err(ResourceError::DeclaredSize { declared: 122, len: 121 })));
    }

    #[test]
    fn table_must_lie_inside_the_file() {
        let mut f = valve_file();
        for (offset, count) in [(0x7FFF_FFFF, 3), (0xFFFF_FF00, 3), (8, 0x7FFF_FFFF), (8, 0xFFFF_FFFF), (8, 11)] {
            put(&mut f, 8, offset);
            put(&mut f, 12, count);
            assert!(matches!(parse(&f), Err(ResourceError::BlockTable { .. })), "{offset:#x} {count:#x}");
        }
    }

    #[test]
    fn huge_block_count_on_a_tiny_file_fails_before_allocating() {
        let mut f = vec![0; 16];
        f[4] = 12;
        put(&mut f, 8, 8);
        put(&mut f, 12, 0x7FFF_FFFF);
        assert!(matches!(parse(&f), Err(ResourceError::BlockTable { count: 0x7FFF_FFFF, len: 16, .. })));
    }

    #[test]
    fn blocks_must_lie_inside_the_file() {
        // DATA's offset field is at 44 in the hand-written file, its size field at 48.
        for (rel, size) in [(68, 10), (-100i32 as u32, 5), (0x7FFF_FFFF, 0xFFFF_FFFF), (0xFFFF_FFFF, 0xFFFF_FFFF)] {
            let mut f = valve_file();
            put(&mut f, 44, rel);
            put(&mut f, 48, size);
            assert!(matches!(parse(&f), Err(ResourceError::BlockRange { index: 2, kind: FourCC::DATA, .. })), "{rel:#x} {size:#x}");
        }
    }

    #[test]
    fn negative_offsets_inside_the_file_are_read() {
        let mut f = valve_file();
        // DATA pointing back at the table entry of RED2: odd, but inside the file.
        put(&mut f, 44, -16i32 as u32);
        let h = parse(&f).unwrap();
        assert_eq!((h.blocks[2].offset, h.blocks[2].size), (Some(28), 5));
    }

    // `n` blocks that each cover the whole file, header included.
    fn covering(n: usize) -> Vec<u8> {
        let len = 16 + 12 * n;
        let mut f = vec![0; len];
        f[4] = 12;
        put(&mut f, 8, 8);
        put(&mut f, 12, n as u32);
        for i in 0..n {
            let e = 16 + 12 * i;
            f[e..e + 4].copy_from_slice(b"DATA");
            put(&mut f, e + 4, (-(e as i32 + 4)) as u32);
            put(&mut f, e + 8, len as u32);
        }
        f
    }

    #[test]
    fn overlapping_blocks_are_read_until_they_outgrow_the_file() {
        assert_eq!(parse(&covering(1)).unwrap().blocks, [BlockInfo { kind: FourCC::DATA, offset: Some(0), size: 28 }]);
        assert!(matches!(parse(&covering(2)), Err(ResourceError::Overlap { total: 80, len: 40 })));
    }

    #[test]
    fn no_blocks_is_a_resource() {
        let h = parse(&packed(&[])).unwrap();
        assert!(h.blocks.is_empty());
        assert_eq!(h.end(), 16);
    }
}
