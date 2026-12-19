//! Folder listings.

use crate::entry::VpkEntry;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderInfo {
    pub name: String,
    /// Number of files below this folder, counting subfolders.
    pub file_count: usize,
}

/// One level of the archive's folder tree.
#[derive(Debug)]
pub struct DirListing<'a> {
    pub folders: Vec<FolderInfo>,
    pub files: Vec<VpkEntry<'a>>,
}
