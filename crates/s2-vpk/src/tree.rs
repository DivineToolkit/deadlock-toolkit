//! The directory tree: ext -> dir -> name -> entry, each level ended by an empty string.

use crate::entry::{EntryTable, Record};
use crate::error::{Result, VpkError};
use crate::writer::{MAX_DIRECTORY, MAX_EXTENSION, MAX_FILE_NAME};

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
    /// A NUL-terminated string of at most `max` bytes that must be valid UTF-8 on its own.
    fn text(&mut self, max: usize) -> Result<&'a [u8]> {
        let s = self.cstr()?;
        if s.len() > max {
            return Err(VpkError::BadTree("string too long"));
        }
        std::str::from_utf8(s).map_err(|_| VpkError::BadTree("non-utf8 string"))?;
        Ok(s)
    }
    fn cstr(&mut self) -> Result<&'a [u8]> {
        let rest = &self.buf[self.pos.min(self.buf.len())..];
        let len = memchr::memchr(0, rest).ok_or(VpkError::BadTree("unterminated string"))?;
        self.pos += len + 1;
        Ok(&rest[..len])
    }
}

pub(crate) fn arena_u32(n: usize) -> Result<u32> {
    u32::try_from(n).map_err(|_| VpkError::BadTree("tree over 4 GB"))
}

/// Parse `tree` into entries. The buffer is kept: preloads point into it.
pub(crate) fn parse_tree(tree: Vec<u8>) -> Result<EntryTable> {
    let mut records = Vec::with_capacity(tree.len() / 48);
    let mut paths: Vec<u8> = Vec::with_capacity(tree.len() * 3 / 2);
    let mut c = Cursor { buf: &tree, pos: 0 };
    loop {
        let ext = c.text(MAX_EXTENSION)?;
        if ext.is_empty() {
            break;
        }
        let ext: &[u8] = if ext == b" " { b"" } else { ext };
        loop {
            let dir = c.text(MAX_DIRECTORY)?;
            if dir.is_empty() {
                break;
            }
            let dir: &[u8] = if dir == b" " { b"" } else { dir };
            loop {
                let name = c.text(MAX_FILE_NAME)?;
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
                let path_start = arena_u32(start)?;
                records.push(Record { path_start, path_len: arena_u32(paths.len())? - path_start, crc, archive, preload_len, preload_at, offset, length });
            }
        }
    }
    // Every piece was checked as it was read; pieces joined by ASCII separators stay valid.
    let paths = String::from_utf8(paths).map_err(|_| VpkError::BadTree("non-utf8 string"))?;
    Ok(EntryTable { records, paths, tree })
}

#[cfg(test)]
mod tests {
    use crate::testutil::{build, tf, tmp_dir};
    use crate::{VpkArchive, VpkError};

    fn entry(t: &mut Vec<u8>, name: &[u8]) {
        t.extend_from_slice(name);
        t.push(0);
        t.extend_from_slice(&[0; 6]);
        t.extend_from_slice(&0x7FFFu16.to_le_bytes());
        t.extend_from_slice(&[0; 8]);
        t.extend_from_slice(&0xFFFFu16.to_le_bytes());
    }

    /// Open a v1 archive with one extension, one directory and the given raw names.
    fn open_raw(tag: &str, ext: &[u8], dir: &[u8], names: &[&[u8]]) -> Result<VpkArchive> {
        let (mut t, d) = (Vec::new(), tmp_dir(tag));
        for s in [ext, dir] {
            t.extend_from_slice(s);
            t.push(0);
        }
        for n in names {
            entry(&mut t, n);
        }
        t.extend_from_slice(&[0, 0, 0]);
        let mut f = Vec::new();
        f.extend_from_slice(&crate::VPK_SIGNATURE.to_le_bytes());
        f.extend_from_slice(&1u32.to_le_bytes());
        f.extend_from_slice(&(t.len() as u32).to_le_bytes());
        f.extend_from_slice(&t);
        let p = d.join("pak01_dir.vpk");
        std::fs::write(&p, f).unwrap();
        let r = VpkArchive::open(&p);
        std::fs::remove_dir_all(d).ok();
        r
    }

    type Result<T> = std::result::Result<T, VpkError>;

    fn assert_non_utf8(r: Result<VpkArchive>) {
        let e = r.expect_err("must be rejected");
        assert_eq!(e.to_string(), "corrupt VPK tree: non-utf8 string");
    }

    #[test]
    fn character_split_across_two_names_is_rejected() {
        assert_non_utf8(open_raw("utf8-split", b" ", b" ", &[b"a\xC3", b"\xA9b"]));
    }

    #[test]
    fn invalid_byte_in_one_name_is_rejected() {
        assert_non_utf8(open_raw("utf8-name", b" ", b" ", &[b"ok", b"a\xFFb"]));
    }

    #[test]
    fn invalid_extension_or_directory_is_rejected() {
        assert_non_utf8(open_raw("utf8-ext", b"t\xC3", b" ", &[b"a"]));
        assert_non_utf8(open_raw("utf8-dir", b"txt", b"d\xFF", &[b"a"]));
        assert_non_utf8(open_raw("utf8-ext-empty", b"t\xC3", b" ", &[]));
        assert_non_utf8(open_raw("utf8-dir-empty", b"txt", b"d\xFF", &[]));
    }

    #[test]
    fn neighbouring_multibyte_paths_are_found() {
        let dir = tmp_dir("utf8-neighbours");
        let files = [tf("\u{e9}", b"1"), tf("\u{fc}", b"2"), tf("d/\u{e9}.t", b"3"), tf("d/\u{fc}", b"4")];
        let v = VpkArchive::open(build(&dir, &files, 2)).unwrap();
        assert_eq!(v.entries().len(), 4);
        for p in ["\u{e9}", "\u{fc}", "d/\u{e9}.t", "d/\u{fc}"] {
            assert_eq!(v.get(p).map(|e| e.path()), Some(p));
        }
        let top = v.read_dir("");
        let names: Vec<_> = top.files.iter().map(|e| e.path()).collect();
        assert_eq!(names, ["\u{e9}", "\u{fc}"]);
        assert_eq!(top.folders.iter().map(|f| (f.name.as_str(), f.file_count)).collect::<Vec<_>>(), [("d", 2)]);
        let hits: Vec<_> = v.search("\u{c9}").map(|e| e.path()).collect();
        assert_eq!(hits, ["\u{e9}", "d/\u{e9}.t"]);
        assert_eq!(v.search("\u{fc}").count(), 2);
        std::fs::remove_dir_all(dir).ok();
    }

    fn assert_too_long(r: Result<VpkArchive>) {
        let e = r.expect_err("must be rejected");
        assert_eq!(e.to_string(), "corrupt VPK tree: string too long");
    }

    #[test]
    fn extension_limit_is_128_bytes() {
        assert!(open_raw("ext-128", &[b'e'; 128], b" ", &[b"a"]).is_ok());
        assert_too_long(open_raw("ext-129", &[b'e'; 129], b" ", &[b"a"]));
    }

    #[test]
    fn directory_limit_is_128_bytes() {
        assert!(open_raw("dir-128", b" ", &[b'd'; 128], &[b"a"]).is_ok());
        assert_too_long(open_raw("dir-129", b" ", &[b'd'; 129], &[b"a"]));
    }

    #[test]
    fn file_name_limit_is_260_bytes() {
        assert!(open_raw("name-260", b" ", b" ", &[&[b'n'; 260]]).is_ok());
        assert_too_long(open_raw("name-261", b" ", b" ", &[&[b'n'; 261]]));
    }

    #[test]
    fn one_huge_directory_with_many_names_is_rejected() {
        let names: Vec<Vec<u8>> = (0..5000).map(|i| format!("n{i}").into_bytes()).collect();
        let refs: Vec<&[u8]> = names.iter().map(Vec::as_slice).collect();
        assert_too_long(open_raw("hostile", b"txt", &[b'd'; 30_000], &refs));
    }
}
