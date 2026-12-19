use std::fmt;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

/// One tree entry as plain data: its path and preload are ranges into [`EntryTable`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Record {
    pub path_start: u32,
    pub path_len: u32,
    pub crc: u32,
    pub archive: u16,
    pub preload_len: u16,
    pub preload_at: u32,
    pub offset: u32,
    pub length: u32,
}

/// All entries of an archive: records, one path arena, and the tree buffer that holds preloads.
#[derive(Default)]
pub(crate) struct EntryTable {
    pub records: Vec<Record>,
    pub paths: String,
    pub tree: Vec<u8>,
}

impl EntryTable {
    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn path(&self, index: usize) -> &str {
        let r = &self.records[index];
        let start = r.path_start as usize;
        &self.paths[start..start + r.path_len as usize]
    }

    pub fn entry(&self, index: usize) -> VpkEntry<'_> {
        VpkEntry { table: self, index }
    }
}

/// A file in an archive. Cheap to copy; borrows the archive.
#[derive(Clone, Copy)]
pub struct VpkEntry<'a> {
    table: &'a EntryTable,
    index: usize,
}

impl<'a> VpkEntry<'a> {
    fn record(&self) -> &'a Record {
        &self.table.records[self.index]
    }

    pub(crate) fn table(&self) -> &'a EntryTable {
        self.table
    }

    pub(crate) fn index(&self) -> usize {
        self.index
    }

    /// Full path inside the archive, `/`-separated, e.g. `sounds/vo/abrams/hello.vsnd_c`.
    pub fn path(&self) -> &'a str {
        self.table.path(self.index)
    }

    pub fn crc(&self) -> u32 {
        self.record().crc
    }

    pub fn archive_index(&self) -> u16 {
        self.record().archive
    }

    /// Offset inside the data archive (or embedded data block).
    pub fn offset(&self) -> u32 {
        self.record().offset
    }

    /// Bytes stored in the data archive (excludes preload).
    pub fn length(&self) -> u32 {
        self.record().length
    }

    /// Bytes stored directly in the tree.
    pub fn preload(&self) -> &'a [u8] {
        let r = self.record();
        let start = r.preload_at as usize;
        &self.table.tree[start..start + usize::from(r.preload_len)]
    }

    /// Total file size in bytes.
    pub fn size(&self) -> u64 {
        u64::from(self.record().preload_len) + u64::from(self.record().length)
    }

    /// Text after the last `.` of the file name; `""` when it has none.
    pub fn extension(&self) -> &'a str {
        let name = self.path().rsplit('/').next().unwrap_or_default();
        name.rsplit_once('.').map_or("", |(_, e)| e)
    }

    /// Relative path that is safe to join onto an output directory.
    pub fn safe_relative_path(&self) -> Option<PathBuf> {
        safe_relative_path(self.path())
    }
}

impl fmt::Debug for VpkEntry<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VpkEntry")
            .field("path", &self.path())
            .field("crc", &self.crc())
            .field("archive_index", &self.archive_index())
            .field("offset", &self.offset())
            .field("length", &self.length())
            .field("preload", &self.preload().len())
            .finish()
    }
}

/// `None` if `path` would escape the output directory (`..`, absolute, drive prefix) or is empty.
pub(crate) fn safe_relative_path(path: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for comp in Path::new(path).components() {
        match comp {
            Component::Normal(c) => out.push(c),
            _ => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// The entries of an archive, in tree order.
#[derive(Clone, Copy)]
pub struct Entries<'a> {
    table: &'a EntryTable,
}

impl<'a> Entries<'a> {
    pub(crate) fn new(table: &'a EntryTable) -> Self {
        Self { table }
    }

    pub fn len(&self) -> usize {
        self.table.len()
    }

    pub fn is_empty(&self) -> bool {
        self.table.len() == 0
    }

    pub fn get(&self, index: usize) -> Option<VpkEntry<'a>> {
        (index < self.table.len()).then(|| self.table.entry(index))
    }

    pub fn iter(&self) -> EntryIter<'a> {
        EntryIter { table: self.table, range: 0..self.table.len() }
    }
}

impl fmt::Debug for Entries<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entries").field("len", &self.len()).finish()
    }
}

impl<'a> IntoIterator for Entries<'a> {
    type Item = VpkEntry<'a>;
    type IntoIter = EntryIter<'a>;

    fn into_iter(self) -> EntryIter<'a> {
        self.iter()
    }
}

#[derive(Clone)]
pub struct EntryIter<'a> {
    table: &'a EntryTable,
    range: Range<usize>,
}

impl fmt::Debug for EntryIter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EntryIter").field("range", &self.range).finish()
    }
}

impl<'a> Iterator for EntryIter<'a> {
    type Item = VpkEntry<'a>;

    fn next(&mut self) -> Option<VpkEntry<'a>> {
        self.range.next().map(|i| self.table.entry(i))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.range.size_hint()
    }
}

impl DoubleEndedIterator for EntryIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.range.next_back().map(|i| self.table.entry(i))
    }
}

impl ExactSizeIterator for EntryIter<'_> {}
