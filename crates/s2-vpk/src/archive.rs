use std::fmt;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::dirs::{DirListing, DirTree};
use crate::entry::{Entries, EntryTable, VpkEntry};
use crate::error::{Result, VpkError};
use crate::index::PathIndex;
use crate::search::SearchIndex;
use crate::sections::{Header, Sections, TrailerCheck};
use crate::tree::parse_tree;
use crate::{crc32, EMBEDDED_ARCHIVE};

pub struct VpkArchive {
    dir_path: PathBuf,
    /// Kept open: the dir file can be renamed or replaced and still be read.
    dir_file: File,
    /// Numbered data archives, opened on first read and then kept.
    archives: Vec<OnceLock<File>>,
    /// Where embedded data starts inside the dir file (header + tree).
    data_offset: u64,
    entries: EntryTable,
    index: PathIndex,
    dirs: DirTree,
    search: SearchIndex,
    sections: Sections,
}

impl fmt::Debug for VpkArchive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VpkArchive").field("dir_path", &self.dir_path).field("version", &self.version()).field("entries", &self.entries.len()).finish()
    }
}

impl VpkArchive {
    /// Open a `*_dir.vpk` file and parse its tree. File data is read lazily.
    pub fn open(dir_path: impl AsRef<Path>) -> Result<Self> {
        let dir_path = dir_path.as_ref().to_path_buf();
        let mut dir_file = File::open(&dir_path)?;
        let header = Header::read(&mut dir_file)?;
        let file_len = dir_file.metadata()?.len();
        // A declared tree size beyond the file is an error before any allocation.
        if header.byte_len() + u64::from(header.tree_size) > file_len {
            return Err(VpkError::Truncated);
        }
        let mut tree = vec![0u8; header.tree_size as usize];
        read_exact_or_truncated(&mut dir_file, &mut tree)?;
        let entries = parse_tree(tree)?;
        let sections = Sections::read(&dir_file, header, file_len)?;
        let last = entries.records.iter().map(|r| r.archive).filter(|&a| a != EMBEDDED_ARCHIVE).max();
        let archives = (0..last.map_or(0, |a| usize::from(a) + 1)).map(|_| OnceLock::new()).collect();
        Ok(Self {
            index: PathIndex::build(&entries),
            dirs: DirTree::build(&entries),
            search: SearchIndex::build(&entries),
            data_offset: header.byte_len() + u64::from(header.tree_size),
            dir_path,
            dir_file,
            archives,
            entries,
            sections,
        })
    }

    pub fn version(&self) -> u32 {
        self.sections.header.version
    }

    pub fn dir_path(&self) -> &Path {
        &self.dir_path
    }

    pub fn entries(&self) -> Entries<'_> {
        Entries::new(&self.entries)
    }

    pub fn get(&self, path: &str) -> Option<VpkEntry<'_>> {
        self.index.get(&self.entries, path).map(|i| self.entries.entry(i))
    }

    /// Case-insensitive substring search over entry paths.
    pub fn search<'a>(&'a self, query: &str) -> impl Iterator<Item = VpkEntry<'a>> + use<'a> {
        self.search.find(query).map(move |i| self.entries.entry(i))
    }

    /// List one folder level. `dir` is `""` for the root, else e.g. `"sounds/vo"`
    /// (leading/trailing `/` tolerated). Folders carry a recursive file count.
    pub fn read_dir(&self, dir: &str) -> DirListing<'_> {
        self.dirs.listing(&self.entries, dir)
    }

    pub(crate) fn dir_tree(&self) -> &DirTree {
        &self.dirs
    }

    pub(crate) fn table(&self) -> &EntryTable {
        &self.entries
    }

    /// Header fields and the v2 sections after the data.
    pub fn sections(&self) -> &Sections {
        &self.sections
    }

    /// Recompute the trailer's MD5s. Reads the whole dir file.
    pub fn verify_trailer(&self) -> Result<TrailerCheck> {
        self.sections.verify(&self.dir_file, &self.entries.tree)
    }

    /// Path of numbered data archive `index`, derived from the dir file name.
    pub fn archive_path(&self, index: u16) -> Result<PathBuf> {
        let name = self.dir_path.file_name().and_then(|n| n.to_str()).ok_or_else(|| VpkError::BadDirName(self.dir_path.clone()))?;
        let stem = name.strip_suffix("_dir.vpk").ok_or_else(|| VpkError::BadDirName(self.dir_path.clone()))?;
        Ok(self.dir_path.with_file_name(format!("{stem}_{index:03}.vpk")))
    }

    fn data_file(&self, index: u16) -> Result<&File> {
        if index == EMBEDDED_ARCHIVE {
            return Ok(&self.dir_file);
        }
        let cell = self.archives.get(usize::from(index)).ok_or(VpkError::BadTree("archive index out of range"))?;
        if let Some(f) = cell.get() {
            return Ok(f);
        }
        let path = self.archive_path(index)?;
        let f = File::open(&path).map_err(|e| if e.kind() == io::ErrorKind::NotFound { VpkError::MissingArchive(path) } else { VpkError::Io(e) })?;
        Ok(cell.get_or_init(|| f))
    }

    /// Read a whole file (preload + archive data) into memory.
    pub fn read(&self, entry: VpkEntry<'_>) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(entry.size() as usize);
        out.extend_from_slice(entry.preload());
        if entry.length() > 0 {
            let base = if entry.archive_index() == EMBEDDED_ARCHIVE { self.data_offset } else { 0 };
            let file = self.data_file(entry.archive_index())?;
            let start = out.len();
            out.resize(start + entry.length() as usize, 0);
            read_at(file, &mut out[start..], base + u64::from(entry.offset()))?;
        }
        Ok(out)
    }

    /// Like [`read`](Self::read) but also checks the stored CRC32.
    pub fn read_verified(&self, entry: VpkEntry<'_>) -> Result<Vec<u8>> {
        let data = self.read(entry)?;
        let actual = crc32(&data);
        if actual != entry.crc() {
            return Err(VpkError::CrcMismatch { path: entry.path().to_owned(), expected: entry.crc(), actual });
        }
        Ok(data)
    }

    /// Extract one entry under `out_dir`, keeping its folder structure.
    /// Returns the written path. Refuses paths that would escape `out_dir`.
    pub fn extract(&self, entry: VpkEntry<'_>, out_dir: impl AsRef<Path>) -> Result<PathBuf> {
        let rel = entry.safe_relative_path().ok_or(VpkError::BadTree("entry path escapes output directory"))?;
        let dest = out_dir.as_ref().join(rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&dest, self.read(entry)?)?;
        Ok(dest)
    }
}

pub(crate) fn read_exact_or_truncated(r: &mut impl io::Read, buf: &mut [u8]) -> Result<()> {
    r.read_exact(buf).map_err(|e| if e.kind() == io::ErrorKind::UnexpectedEof { VpkError::Truncated } else { VpkError::Io(e) })
}

/// Fill `buf` from `offset` without moving a shared cursor.
pub(crate) fn read_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> Result<()> {
    while !buf.is_empty() {
        match positional_read(file, buf, offset) {
            Ok(0) => return Err(VpkError::Truncated),
            Ok(n) => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(VpkError::Io(e)),
        }
    }
    Ok(())
}

#[cfg(windows)]
fn positional_read(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buf, offset)
}

#[cfg(unix)]
fn positional_read(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buf, offset)
}
