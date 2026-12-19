use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::dirs::{DirListing, FolderInfo};
use crate::entry::{Entries, EntryTable, VpkEntry};
use crate::error::{Result, VpkError};
use crate::index::PathIndex;
use crate::tree::parse_tree;
use crate::{crc32, EMBEDDED_ARCHIVE, VPK_SIGNATURE};

pub struct VpkArchive {
    dir_path: PathBuf,
    /// The dir file, kept open: it can be renamed or moved (a mod turned off) and still be read.
    file: std::sync::Mutex<File>,
    version: u32,
    /// Where embedded data starts inside the dir file (header + tree).
    data_offset: u64,
    entries: EntryTable,
    index: PathIndex,
}

impl fmt::Debug for VpkArchive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VpkArchive").field("dir_path", &self.dir_path).field("version", &self.version).field("entries", &self.entries.len()).finish()
    }
}

impl VpkArchive {
    /// Open a `*_dir.vpk` file and parse its tree. File data is read lazily.
    pub fn open(dir_path: impl AsRef<Path>) -> Result<Self> {
        let dir_path = dir_path.as_ref().to_path_buf();
        let mut f = File::open(&dir_path)?;

        let mut head = [0u8; 12];
        read_exact_or_truncated(&mut f, &mut head)?;
        let word = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        let sig = word(0);
        if sig != VPK_SIGNATURE {
            return Err(VpkError::BadSignature(sig));
        }
        let version = word(4);
        let tree_size = u64::from(word(8));

        let header_size: u64 = match version {
            1 => 12,
            2 => {
                // 4 extra u32 fields we do not need, but must skip.
                let mut extra = [0u8; 16];
                read_exact_or_truncated(&mut f, &mut extra)?;
                28
            }
            v => return Err(VpkError::UnsupportedVersion(v)),
        };

        let mut tree = vec![0u8; tree_size as usize];
        read_exact_or_truncated(&mut f, &mut tree)?;
        let entries = parse_tree(tree)?;
        let index = PathIndex::build(&entries);
        Ok(Self { dir_path, file: std::sync::Mutex::new(f), version, data_offset: header_size + tree_size, entries, index })
    }

    pub fn version(&self) -> u32 {
        self.version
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
        let q = query.to_lowercase();
        self.entries().iter().filter(move |e| q.is_empty() || e.path().to_lowercase().contains(&q))
    }

    /// List one folder level. `dir` is `""` for the root, else e.g. `"sounds/vo"`
    /// (leading/trailing `/` tolerated). Folders carry a recursive file count.
    pub fn read_dir(&self, dir: &str) -> DirListing<'_> {
        let dir = dir.trim_matches('/');
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let mut folders: BTreeMap<&str, usize> = BTreeMap::new();
        let mut files: Vec<VpkEntry<'_>> = Vec::new();
        for e in self.entries() {
            let Some(rest) = e.path().strip_prefix(prefix.as_str()) else { continue };
            match rest.split_once('/') {
                Some((name, _)) => *folders.entry(name).or_insert(0) += 1,
                None => files.push(e),
            }
        }
        files.sort_by(|a, b| a.path().cmp(b.path()));
        DirListing { folders: folders.into_iter().map(|(name, file_count)| FolderInfo { name: name.to_string(), file_count }).collect(), files }
    }

    /// Path of numbered data archive `index`, derived from the dir file name.
    pub fn archive_path(&self, index: u16) -> Result<PathBuf> {
        let name = self.dir_path.file_name().and_then(|n| n.to_str()).ok_or_else(|| VpkError::BadDirName(self.dir_path.clone()))?;
        let stem = name.strip_suffix("_dir.vpk").ok_or_else(|| VpkError::BadDirName(self.dir_path.clone()))?;
        Ok(self.dir_path.with_file_name(format!("{stem}_{index:03}.vpk")))
    }

    /// Read a whole file (preload + archive data) into memory.
    pub fn read(&self, entry: VpkEntry<'_>) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(entry.size() as usize);
        out.extend_from_slice(entry.preload());
        if entry.length() > 0 {
            let start = out.len();
            out.resize(start + entry.length() as usize, 0);
            if entry.archive_index() == EMBEDDED_ARCHIVE {
                let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
                f.seek(SeekFrom::Start(self.data_offset + u64::from(entry.offset())))?;
                read_exact_or_truncated(&mut *f, &mut out[start..])?;
                return Ok(out);
            }
            let path = self.archive_path(entry.archive_index())?;
            let mut f =
                File::open(&path).map_err(|e| if e.kind() == io::ErrorKind::NotFound { VpkError::MissingArchive(path.clone()) } else { VpkError::Io(e) })?;
            f.seek(SeekFrom::Start(u64::from(entry.offset())))?;
            read_exact_or_truncated(&mut f, &mut out[start..])?;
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

fn read_exact_or_truncated(r: &mut impl Read, buf: &mut [u8]) -> Result<()> {
    r.read_exact(buf).map_err(|e| if e.kind() == io::ErrorKind::UnexpectedEof { VpkError::Truncated } else { VpkError::Io(e) })
}
