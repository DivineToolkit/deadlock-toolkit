//! The folder tree, built once at open.

use std::collections::HashMap;

use foldhash::fast::RandomState;

use crate::entry::{EntryTable, VpkEntry};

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

pub(crate) struct DirNode {
    /// Byte range of the folder name inside the path arena.
    name: (u32, u32),
    pub parent: u32,
    /// Child folders, sorted by name.
    pub folders: Vec<u32>,
    /// Entries at this level, sorted by path.
    pub files: Vec<u32>,
    /// Entries below this folder, subfolders included.
    pub count: u32,
}

/// Folders of the archive, split on `/` exactly like the paths.
pub(crate) struct DirTree {
    pub nodes: Vec<DirNode>,
    /// Folder of each entry.
    pub entry_node: Vec<u32>,
}

pub(crate) const ROOT: u32 = 0;

impl DirTree {
    pub fn build(entries: &EntryTable) -> Self {
        let mut nodes = vec![DirNode { name: (0, 0), parent: ROOT, folders: Vec::new(), files: Vec::new(), count: 0 }];
        let mut lookup: HashMap<(u32, &str), u32, RandomState> = HashMap::default();
        let mut entry_node = Vec::with_capacity(entries.len());
        // Entries come grouped by directory, so the last folder is usually the next one too.
        let mut last: Option<(&str, u32)> = None;
        for i in 0..entries.len() {
            let path = entries.path(i);
            let start = entries.records[i].path_start;
            let node = match path.rfind('/') {
                None => ROOT,
                Some(cut) => {
                    let folder = &path[..cut];
                    match last {
                        Some((f, n)) if f == folder => n,
                        _ => {
                            let mut node = ROOT;
                            let mut at = 0usize;
                            for comp in folder.split('/') {
                                node = match lookup.get(&(node, comp)) {
                                    Some(&n) => n,
                                    None => {
                                        let id = nodes.len() as u32;
                                        let name = (start + at as u32, comp.len() as u32);
                                        nodes.push(DirNode { name, parent: node, folders: Vec::new(), files: Vec::new(), count: 0 });
                                        nodes[node as usize].folders.push(id);
                                        lookup.insert((node, comp), id);
                                        id
                                    }
                                };
                                at += comp.len() + 1;
                            }
                            last = Some((folder, node));
                            node
                        }
                    }
                }
            };
            nodes[node as usize].files.push(i as u32);
            entry_node.push(node);
        }
        drop(lookup);
        let name_of = |nodes: &[DirNode], n: u32| -> (u32, u32) { nodes[n as usize].name };
        for n in 0..nodes.len() {
            let mut folders = std::mem::take(&mut nodes[n].folders);
            folders.sort_by(|&a, &b| span(entries, name_of(&nodes, a)).cmp(span(entries, name_of(&nodes, b))));
            nodes[n].folders = folders;
            sort_by_path(entries, &mut nodes[n].files);
        }
        // Children always have higher ids than their parent.
        for n in (0..nodes.len()).rev() {
            let total = nodes[n].count + nodes[n].files.len() as u32;
            nodes[n].count = total;
            if n != ROOT as usize {
                let parent = nodes[n].parent as usize;
                nodes[parent].count += total;
            }
        }
        Self { nodes, entry_node }
    }

    pub fn name<'a>(&self, entries: &'a EntryTable, node: u32) -> &'a str {
        span(entries, self.nodes[node as usize].name)
    }

    /// The folder `dir` (`""` = root; leading and trailing `/` ignored).
    pub fn find(&self, entries: &EntryTable, dir: &str) -> Option<u32> {
        let dir = dir.trim_matches('/');
        let mut node = ROOT;
        if dir.is_empty() {
            return Some(node);
        }
        for comp in dir.split('/') {
            let kids = &self.nodes[node as usize].folders;
            let at = kids.binary_search_by(|&k| self.name(entries, k).cmp(comp)).ok()?;
            node = kids[at];
        }
        Some(node)
    }

    pub fn listing<'a>(&self, entries: &'a EntryTable, dir: &str) -> DirListing<'a> {
        let Some(node) = self.find(entries, dir) else {
            return DirListing { folders: Vec::new(), files: Vec::new() };
        };
        let n = &self.nodes[node as usize];
        DirListing {
            folders: n
                .folders
                .iter()
                .map(|&k| FolderInfo { name: self.name(entries, k).to_owned(), file_count: self.nodes[k as usize].count as usize })
                .collect(),
            files: n.files.iter().map(|&i| entries.entry(i as usize)).collect(),
        }
    }
}

/// Sort one folder's files by path, keyed on the first 8 bytes of the name.
fn sort_by_path(entries: &EntryTable, files: &mut [u32]) {
    let Some(&first) = files.first() else { return };
    let skip = entries.path(first as usize).rfind('/').map_or(0, |p| p + 1);
    let mut keys: Vec<(u64, u32)> = files
        .iter()
        .map(|&i| {
            let name = &entries.path(i as usize).as_bytes()[skip..];
            let mut head = [0u8; 8];
            let n = name.len().min(8);
            head[..n].copy_from_slice(&name[..n]);
            (u64::from_be_bytes(head), i)
        })
        .collect();
    keys.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| entries.path(a.1 as usize).cmp(entries.path(b.1 as usize))).then(a.1.cmp(&b.1)));
    for (slot, (_, i)) in files.iter_mut().zip(keys) {
        *slot = i;
    }
}

fn span(entries: &EntryTable, (start, len): (u32, u32)) -> &str {
    &entries.paths[start as usize..(start + len) as usize]
}

#[cfg(test)]
mod tests {
    use super::ROOT;
    use crate::testutil::{build, sample, tmp_dir};
    use crate::VpkArchive;

    #[test]
    fn tree_counts_files_below_each_folder() {
        let dir = tmp_dir("dirtree");
        let vpk = VpkArchive::open(build(&dir, &sample(), 2)).unwrap();
        let (t, table) = (vpk.dir_tree(), vpk.table());
        assert_eq!(t.nodes[ROOT as usize].count, 4);
        let sounds = t.find(table, "sounds").unwrap();
        assert_eq!(t.nodes[sounds as usize].count, 2);
        let abrams = t.find(table, "/sounds/vo/abrams/").unwrap();
        assert_eq!((t.name(table, abrams), t.nodes[abrams as usize].files.len()), ("abrams", 2));
        assert!(t.find(table, "sound").is_none());
        assert_eq!(t.entry_node[vpk.get("readme").unwrap().index()], ROOT);
        std::fs::remove_dir_all(dir).ok();
    }
}
