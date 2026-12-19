//! The directory tree: ext -> dir -> name -> entry, each level ended by an empty string.

use crate::entry::{EntryTable, Record};
use crate::error::{Result, VpkError};

pub(crate) const ENTRY_TERMINATOR: u16 = 0xFFFF;

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(VpkError::Truncated)?;
        let s = self.buf.get(self.pos..end).ok_or(VpkError::Truncated)?;
        self.pos = end;
        Ok(s)
    }
    fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn cstr(&mut self) -> Result<&'a [u8]> {
        let rest = &self.buf[self.pos.min(self.buf.len())..];
        let len = memchr::memchr(0, rest).ok_or(VpkError::BadTree("unterminated string"))?;
        self.pos += len + 1;
        Ok(&rest[..len])
    }
}

fn arena_u32(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_| VpkError::BadTree("tree over 4 GB"))
}

/// Parse `tree` into entries. The buffer is kept: preloads point into it.
pub(crate) fn parse_tree(tree: Vec<u8>) -> Result<EntryTable> {
    let mut records = Vec::with_capacity(tree.len() / 48);
    let mut paths: Vec<u8> = Vec::with_capacity(tree.len() * 3 / 2);
    let mut c = Cursor { buf: &tree, pos: 0 };
    loop {
        let ext = c.cstr()?;
        if ext.is_empty() {
            break;
        }
        let ext: &[u8] = if ext == b" " { b"" } else { ext };
        loop {
            let dir = c.cstr()?;
            if dir.is_empty() {
                break;
            }
            let dir: &[u8] = if dir == b" " { b"" } else { dir };
            loop {
                let name = c.cstr()?;
                if name.is_empty() {
                    break;
                }
                let crc = c.u32()?;
                let preload_len = c.u16()?;
                let archive = c.u16()?;
                let offset = c.u32()?;
                let length = c.u32()?;
                if c.u16()? != ENTRY_TERMINATOR {
                    return Err(VpkError::BadTree("bad entry terminator"));
                }
                let preload_at = arena_u32(c.pos)?;
                c.take(usize::from(preload_len))?;

                let start = paths.len();
                if !dir.is_empty() {
                    paths.extend_from_slice(dir);
                    paths.push(b'/');
                }
                paths.extend_from_slice(name);
                if !ext.is_empty() {
                    paths.push(b'.');
                    paths.extend_from_slice(ext);
                }
                records.push(Record {
                    path_start: arena_u32(start)?,
                    path_len: arena_u32(paths.len() - start)?,
                    crc,
                    archive,
                    preload_len,
                    preload_at,
                    offset,
                    length,
                });
            }
        }
    }
    // One check for the whole arena instead of one per string.
    let paths = String::from_utf8(paths).map_err(|_| VpkError::BadTree("non-utf8 string"))?;
    Ok(EntryTable { records, paths, tree })
}
