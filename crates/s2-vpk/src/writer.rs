//! Streaming writer for addon VPKs: v2, one `*_dir.vpk`, every file embedded.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use md5::{Digest, Md5};

use crate::error::{NamePart, Result, VpkError};
use crate::sections::{md5, TRAILER_SIZE};
use crate::tree::ENTRY_TERMINATOR;
use crate::{EMBEDDED_ARCHIVE, VPK_SIGNATURE};

/// The engine reads sizes as signed 32-bit: files and the tree stay below 2 GiB.
pub const MAX_SIZE: u64 = i32::MAX as u64;
pub const MAX_EXTENSION: usize = 128;
pub const MAX_DIRECTORY: usize = 128;
pub const MAX_FILE_NAME: usize = 260;

#[derive(Debug, Clone, Copy)]
struct Placed {
    crc: u32,
    offset: u32,
    length: u32,
}

/// What [`VpkWriter::finish`] wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteSummary {
    pub files: usize,
    pub bytes: u64,
    pub file_md5: [u8; 16],
}

/// Streams file data to a temp file; `finish` writes the archive and renames it into place.
#[derive(Debug)]
pub struct VpkWriter {
    target: PathBuf,
    data: BufWriter<File>,
    data_len: u64,
    // ext -> dir -> name, sorted like Valve's trees; a repeated path replaces the earlier one.
    entries: BTreeMap<String, BTreeMap<String, BTreeMap<String, Placed>>>,
}

impl VpkWriter {
    /// Start writing `path`. Its folder is created if missing.
    pub fn create(path: impl AsRef<Path>) -> Result<Self> {
        let target = path.as_ref().to_path_buf();
        let dir = parent_dir(&target);
        std::fs::create_dir_all(&dir)?;
        let data = BufWriter::with_capacity(1 << 20, tempfile::tempfile_in(&dir)?);
        Ok(Self { target, data, data_len: 0, entries: BTreeMap::new() })
    }

    pub fn add(&mut self, path: &str, bytes: &[u8]) -> Result<()> {
        self.add_reader(path, &mut &bytes[..]).map(|_| ())
    }

    /// Stream one file in. Returns its size.
    pub fn add_reader(&mut self, path: &str, reader: &mut impl Read) -> Result<u64> {
        let (ext, dir, name) = split_entry(path)?;
        let offset = check_size("the VPK data", self.data_len, u64::from(u32::MAX))?;
        let mut crc = crc32fast::Hasher::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut len = 0u64;
        loop {
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(VpkError::Io(e)),
            };
            self.data.write_all(&buf[..n])?;
            self.data_len += n as u64;
            len += n as u64;
            crc.update(&buf[..n]);
            check_size(path, len, MAX_SIZE)?;
        }
        check_size("the VPK data", self.data_len, u64::from(u32::MAX))?;
        let placed = Placed { crc: crc.finalize(), offset, length: len as u32 };
        self.entries.entry(ext.to_owned()).or_default().entry(dir.to_owned()).or_default().insert(name.to_owned(), placed);
        Ok(len)
    }

    /// Write header, tree, data and trailer, then move the file into place.
    pub fn finish(self) -> Result<WriteSummary> {
        let Self { target, data, data_len, entries } = self;
        let tree = build_tree(&entries);
        let tree_size = check_size("the VPK tree", tree.len() as u64, MAX_SIZE)?;
        let files = entries.values().flat_map(BTreeMap::values).map(BTreeMap::len).sum();

        let mut data = data.into_inner().map_err(|e| VpkError::Io(e.into_error()))?;
        data.seek(SeekFrom::Start(0))?;
        let out = tempfile::NamedTempFile::new_in(parent_dir(&target))?;
        let mut w = HashingWriter { inner: BufWriter::with_capacity(1 << 20, out.as_file()), md5: Md5::new(), written: 0 };

        let mut header = Vec::with_capacity(28);
        for v in [VPK_SIGNATURE, 2, tree_size, data_len as u32, 0, TRAILER_SIZE, 0] {
            header.extend_from_slice(&v.to_le_bytes());
        }
        w.write_all(&header)?;
        w.write_all(&tree)?;
        io::copy(&mut data, &mut w)?;
        let tree_md5 = md5(&tree);
        let chunk_hashes_md5 = md5(&[]);
        w.write_all(&tree_md5)?;
        w.write_all(&chunk_hashes_md5)?;
        let file_md5: [u8; 16] = w.md5.finalize_reset().into();
        w.inner.write_all(&file_md5)?;
        w.inner.flush()?;
        let bytes = w.written + 16;
        drop(w);
        out.as_file().sync_all()?;
        // std's rename replaces a target that is open elsewhere, as Windows allows.
        let tmp = out.into_temp_path();
        std::fs::rename(&tmp, &target)?;
        let _ = tmp.keep();
        Ok(WriteSummary { files, bytes, file_md5 })
    }
}

/// Pack `files` (`/`-separated path inside the VPK, bytes) into `output`.
/// Later duplicates of a path replace earlier ones. The parent folder is created.
pub fn write_vpk(output: impl AsRef<Path>, files: &[(String, Vec<u8>)]) -> Result<()> {
    let mut w = VpkWriter::create(output)?;
    for (path, bytes) in files {
        w.add(path, bytes)?;
    }
    w.finish().map(|_| ())
}

struct HashingWriter<W: Write> {
    inner: W,
    md5: Md5,
    written: u64,
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.md5.update(&buf[..n]);
        self.written += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn parent_dir(target: &Path) -> PathBuf {
    match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// `what` must stay at or below `max`; returns the size as a `u32` field.
pub(crate) fn check_size(what: &str, size: u64, max: u64) -> Result<u32> {
    if size > max {
        return Err(VpkError::TooLarge { what: what.to_owned(), size, max });
    }
    u32::try_from(size).map_err(|_| VpkError::TooLarge { what: what.to_owned(), size, max: u64::from(u32::MAX) })
}

/// `a/b/c.ext` -> (`ext`, `a/b`, `c`), with `" "` for an empty extension or directory.
pub(crate) fn split_entry(path: &str) -> Result<(&str, &str, &str)> {
    let bad =
        path.is_empty() || path.starts_with('/') || path.contains('\\') || path.contains(':') || path.split('/').any(|s| s.is_empty() || s == "." || s == "..");
    if bad {
        return Err(VpkError::BadPath { path: path.to_owned() });
    }
    if path.bytes().any(|b| b.is_ascii_uppercase()) {
        return Err(VpkError::NotLowercase { path: path.to_owned() });
    }
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    let (name, ext) = match file.rsplit_once('.') {
        Some((n, e)) if !n.is_empty() => (n, e),
        _ => (file, ""),
    };
    let ext = if ext.is_empty() { " " } else { ext };
    let dir = if dir.is_empty() { " " } else { dir };
    for (part, s, max) in [(NamePart::Extension, ext, MAX_EXTENSION), (NamePart::Directory, dir, MAX_DIRECTORY), (NamePart::FileName, name, MAX_FILE_NAME)] {
        if s.len() > max {
            return Err(VpkError::NameTooLong { path: path.to_owned(), part, len: s.len(), max });
        }
    }
    Ok((ext, dir, name))
}

fn build_tree(entries: &BTreeMap<String, BTreeMap<String, BTreeMap<String, Placed>>>) -> Vec<u8> {
    let mut tree = Vec::new();
    let cstr = |t: &mut Vec<u8>, s: &str| {
        t.extend_from_slice(s.as_bytes());
        t.push(0);
    };
    for (ext, dirs) in entries {
        cstr(&mut tree, ext);
        for (dir, names) in dirs {
            cstr(&mut tree, dir);
            for (name, p) in names {
                cstr(&mut tree, name);
                tree.extend_from_slice(&p.crc.to_le_bytes());
                tree.extend_from_slice(&0u16.to_le_bytes());
                tree.extend_from_slice(&EMBEDDED_ARCHIVE.to_le_bytes());
                tree.extend_from_slice(&p.offset.to_le_bytes());
                tree.extend_from_slice(&p.length.to_le_bytes());
                tree.extend_from_slice(&ENTRY_TERMINATOR.to_le_bytes());
            }
            tree.push(0);
        }
        tree.push(0);
    }
    tree.push(0);
    tree
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tmp_dir;
    use crate::{TrailerCheck, VpkArchive};

    fn add_err(path: &str) -> VpkError {
        let dir = tmp_dir("writer-rule");
        let mut w = VpkWriter::create(dir.join("pak01_dir.vpk")).unwrap();
        w.add(path, b"x").unwrap_err()
    }

    #[test]
    fn rejects_uppercase_and_backslash() {
        assert!(matches!(add_err("Models/a.vmdl_c"), VpkError::NotLowercase { .. }));
        assert!(matches!(add_err("models\\a.vmdl_c"), VpkError::BadPath { .. }));
        assert!(matches!(add_err("../a.txt"), VpkError::BadPath { .. }));
    }

    #[test]
    fn enforces_name_lengths() {
        let ext = "e".repeat(MAX_EXTENSION);
        let dir = "d".repeat(MAX_DIRECTORY);
        let name = "n".repeat(MAX_FILE_NAME);
        assert!(split_entry(&format!("{dir}/{name}.{ext}")).is_ok());
        let long = |p: String| match split_entry(&p) {
            Err(VpkError::NameTooLong { part, len, .. }) => (part, len),
            other => panic!("{other:?}"),
        };
        assert_eq!(long(format!("a/b.{ext}e")), (NamePart::Extension, MAX_EXTENSION + 1));
        assert_eq!(long(format!("{dir}d/b.txt")), (NamePart::Directory, MAX_DIRECTORY + 1));
        assert_eq!(long(format!("a/{name}n.txt")), (NamePart::FileName, MAX_FILE_NAME + 1));
    }

    #[test]
    fn size_limit_is_below_two_gib() {
        assert_eq!(check_size("f", MAX_SIZE, MAX_SIZE).unwrap(), i32::MAX as u32);
        assert!(matches!(check_size("f", MAX_SIZE + 1, MAX_SIZE), Err(VpkError::TooLarge { size, .. }) if size == 1 << 31));
    }

    #[test]
    fn writes_the_exact_tree_valve_writes() {
        let dir = tmp_dir("writer-exact");
        let out = dir.join("pak01_dir.vpk");
        let mut w = VpkWriter::create(&out).unwrap();
        w.add("noext", b"AB").unwrap();
        w.add("ui/a.txt", b"C").unwrap();
        w.finish().unwrap();
        let bytes = std::fs::read(&out).unwrap();
        let mut tree = Vec::new();
        // " " ext, " " dir, then "txt" ext, "ui" dir; stem only, one part, embedded, 0xFFFF
        tree.extend_from_slice(b" \0 \0noext\0");
        tree.extend_from_slice(&crc32fast::hash(b"AB").to_le_bytes());
        tree.extend_from_slice(&[0, 0, 0xFF, 0x7F, 0, 0, 0, 0, 2, 0, 0, 0, 0xFF, 0xFF]);
        tree.extend_from_slice(b"\0\0txt\0ui\0a\0");
        tree.extend_from_slice(&crc32fast::hash(b"C").to_le_bytes());
        tree.extend_from_slice(&[0, 0, 0xFF, 0x7F, 2, 0, 0, 0, 1, 0, 0, 0, 0xFF, 0xFF]);
        tree.extend_from_slice(b"\0\0\0");
        let word = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        assert_eq!([word(0), word(4), word(8), word(12), word(16), word(20), word(24)], [VPK_SIGNATURE, 2, tree.len() as u32, 3, 0, 48, 0]);
        assert_eq!(&bytes[28..28 + tree.len()], &tree[..]);
        assert_eq!(&bytes[28 + tree.len()..28 + tree.len() + 3], b"ABC");
        assert_eq!(bytes.len(), 28 + tree.len() + 3 + 48);
    }

    #[test]
    fn sorts_by_extension_directory_name() {
        let dir = tmp_dir("writer-order");
        let out = dir.join("pak01_dir.vpk");
        let mut w = VpkWriter::create(&out).unwrap();
        for p in ["z/b.vtex_c", "a/b.vtex_c", "z/a.vmdl_c", "a/c.vtex_c", "top"] {
            w.add(p, p.as_bytes()).unwrap();
        }
        w.finish().unwrap();
        let v = VpkArchive::open(&out).unwrap();
        let order: Vec<&str> = v.entries().iter().map(|e| e.path()).collect();
        assert_eq!(order, ["top", "z/a.vmdl_c", "a/b.vtex_c", "a/c.vtex_c", "z/b.vtex_c"]);
    }

    #[test]
    fn round_trips_with_correct_sections_and_trailer() {
        let dir = tmp_dir("writer-trip");
        let out = dir.join("pak01_dir.vpk");
        let files: Vec<(String, Vec<u8>)> = (0..50u8).map(|i| (format!("dir{}/file{i}.bin", i % 7), vec![i; usize::from(i) * 997])).collect();
        let mut w = VpkWriter::create(&out).unwrap();
        assert!(!out.exists(), "nothing at the target before finish");
        for (p, d) in &files[..25] {
            w.add(p, d).unwrap();
        }
        for (p, d) in &files[25..] {
            assert_eq!(w.add_reader(p, &mut d.as_slice()).unwrap(), d.len() as u64);
        }
        let summary = w.finish().unwrap();
        assert_eq!(summary.files, 50);
        assert_eq!(summary.bytes, std::fs::metadata(&out).unwrap().len());

        let v = VpkArchive::open(&out).unwrap();
        assert_eq!(v.entries().len(), files.len());
        for (p, d) in &files {
            assert_eq!(&v.read_verified(v.get(p).unwrap()).unwrap(), d, "{p}");
        }
        let s = v.sections();
        let data: u64 = files.iter().map(|f| f.1.len() as u64).sum();
        assert_eq!(u64::from(s.header.file_data_size), data);
        assert_eq!(28 + u64::from(s.header.tree_size) + data + 48, summary.bytes);
        assert!(s.chunk_hashes.is_empty() && s.signature.is_none() && !s.truncated);
        assert_eq!(s.trailer.unwrap().file_md5, summary.file_md5);
        assert_eq!(v.verify_trailer().unwrap(), TrailerCheck::Checked { tree: true, chunk_hashes: true, file: true });
    }

    #[test]
    fn replaces_an_archive_that_is_open() {
        let dir = tmp_dir("writer-replace");
        let out = dir.join("pak01_dir.vpk");
        write_vpk(&out, &[("a.txt".into(), b"one".to_vec())]).unwrap();
        let open = VpkArchive::open(&out).unwrap();
        write_vpk(&out, &[("a.txt".into(), b"two".to_vec())]).unwrap();
        assert_eq!(open.read(open.get("a.txt").unwrap()).unwrap(), b"one");
        let now = VpkArchive::open(&out).unwrap();
        assert_eq!(now.read(now.get("a.txt").unwrap()).unwrap(), b"two");
    }

    #[test]
    fn dropped_writer_leaves_nothing() {
        let dir = tmp_dir("writer-drop");
        let mut w = VpkWriter::create(dir.join("pak01_dir.vpk")).unwrap();
        w.add("a.txt", b"x").unwrap();
        drop(w);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
}
