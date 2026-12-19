//! The directory tree: ext -> dir -> name -> entry, each level ended by an empty string.

use crate::entry::VpkEntry;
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
    fn cstr(&mut self) -> Result<&'a str> {
        let rest = &self.buf[self.pos.min(self.buf.len())..];
        let len = rest.iter().position(|&b| b == 0).ok_or(VpkError::BadTree("unterminated string"))?;
        let s = std::str::from_utf8(&rest[..len]).map_err(|_| VpkError::BadTree("non-utf8 string"))?;
        self.pos += len + 1;
        Ok(s)
    }
}

pub(crate) fn parse_tree(tree: &[u8]) -> Result<Vec<VpkEntry>> {
    let mut c = Cursor { buf: tree, pos: 0 };
    let mut entries = Vec::new();
    loop {
        let ext = c.cstr()?;
        if ext.is_empty() {
            break;
        }
        loop {
            let dir = c.cstr()?;
            if dir.is_empty() {
                break;
            }
            loop {
                let name = c.cstr()?;
                if name.is_empty() {
                    break;
                }
                let crc = c.u32()?;
                let preload_len = usize::from(c.u16()?);
                let archive_index = c.u16()?;
                let offset = c.u32()?;
                let length = c.u32()?;
                if c.u16()? != ENTRY_TERMINATOR {
                    return Err(VpkError::BadTree("bad entry terminator"));
                }
                let preload = c.take(preload_len)?.to_vec();

                let ext = if ext == " " { "" } else { ext };
                let dir = if dir == " " { "" } else { dir };
                let mut path = String::new();
                if !dir.is_empty() {
                    path.push_str(dir);
                    path.push('/');
                }
                path.push_str(name);
                if !ext.is_empty() {
                    path.push('.');
                    path.push_str(ext);
                }
                entries.push(VpkEntry { path, crc, archive_index, offset, length, preload });
            }
        }
    }
    Ok(entries)
}
