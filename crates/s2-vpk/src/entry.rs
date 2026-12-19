use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone)]
pub struct VpkEntry {
    /// Full path inside the archive, `/`-separated, e.g. `sounds/vo/abrams/hello.vsnd_c`.
    pub path: String,
    pub crc: u32,
    pub archive_index: u16,
    /// Offset inside the data archive (or embedded data block).
    pub offset: u32,
    /// Bytes stored in the data archive (excludes preload).
    pub length: u32,
    /// Bytes stored directly in the tree.
    pub preload: Vec<u8>,
}

impl VpkEntry {
    /// Total file size in bytes.
    pub fn size(&self) -> u64 {
        self.preload.len() as u64 + u64::from(self.length)
    }

    pub fn extension(&self) -> &str {
        self.path.rsplit_once('.').map_or("", |(_, e)| e)
    }

    /// Relative path that is safe to join onto an output directory.
    pub fn safe_relative_path(&self) -> Option<PathBuf> {
        safe_relative_path(&self.path)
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
