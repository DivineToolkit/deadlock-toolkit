//! A mod VPK stacked on top of the game's own VPK.
//!
//! Deadlock loads mods the same way: a file in the mod wins, anything the mod
//! does not carry falls back to the game's `pak01_dir.vpk`. [`Layers`] gives
//! the tools that one view, so a model-swap mod still shows (and can edit)
//! the game's voicelines, particles and so on.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{FolderInfo, Result, VpkArchive, VpkEntry, VpkError};

/// Files to pack: path inside the VPK and bytes.
pub type PackedFiles = Vec<(String, Vec<u8>)>;

/// Which archive a file comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The opened (mod) VPK.
    Mod,
    /// Filled in from the game VPK underneath.
    Game,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Mod => "mod",
            Origin::Game => "game",
        }
    }
}

/// One folder level of the merged view.
#[derive(Debug)]
pub struct LayeredListing<'a> {
    pub folders: Vec<FolderInfo>,
    pub files: Vec<(Origin, VpkEntry<'a>)>,
}

// Whether `path`, opened in `cwd`, is `game/citadel/pak01_dir.vpk`: as spelled once made absolute, or as it
// resolves on disk, so that neither `..` nor a linked folder hides the game.
pub(crate) fn is_game_pak(path: &Path, cwd: &Path) -> bool {
    let named = |p: &Path, name: &str| p.file_name().is_some_and(|s| s.eq_ignore_ascii_case(name));
    let in_game = |p: PathBuf| named(&p, "pak01_dir.vpk") && p.ancestors().skip(1).zip(["citadel", "game"]).filter(|(p, name)| named(p, name)).count() == 2;
    let full = cwd.join(path);
    std::path::absolute(&full).is_ok_and(in_game) || std::fs::canonicalize(&full).is_ok_and(in_game)
}

#[derive(Debug)]
pub struct Layers {
    top: Arc<VpkArchive>,
    base: Option<Arc<VpkArchive>>,
    /// Entries of `base` that `top` does not have (indexes into `base.entries()`).
    base_only: Vec<usize>,
    /// Per folder of `base`: files below it that `top` also has.
    shadowed: Vec<u32>,
}

impl Layers {
    /// `top` is what the user opened. `base` is the game VPK under it, if any.
    pub fn new(top: VpkArchive, base: Option<VpkArchive>) -> Self {
        Self::shared(Arc::new(top), base.map(Arc::new))
    }

    /// [`Layers::new`] over archives that others may use too: the game's index is large, so one can serve many mods.
    pub fn shared(top: Arc<VpkArchive>, base: Option<Arc<VpkArchive>>) -> Self {
        let (mut base_only, mut shadowed) = (Vec::new(), Vec::new());
        if let Some(b) = &base {
            let tree = b.dir_tree();
            shadowed = vec![0u32; tree.nodes.len()];
            for e in b.entries() {
                if top.get(e.path()).is_none() {
                    base_only.push(e.index());
                    continue;
                }
                let mut node = tree.entry_node[e.index()];
                loop {
                    shadowed[node as usize] += 1;
                    if node == crate::dirs::ROOT {
                        break;
                    }
                    node = tree.nodes[node as usize].parent;
                }
            }
        }
        Self { top, base, base_only, shadowed }
    }

    pub fn top(&self) -> &VpkArchive {
        &self.top
    }
    pub fn base(&self) -> Option<&VpkArchive> {
        self.base.as_deref()
    }
    /// The opened archive, to share it.
    pub fn top_arc(&self) -> &Arc<VpkArchive> {
        &self.top
    }
    /// The game's archive, to share it.
    pub fn base_arc(&self) -> Option<&Arc<VpkArchive>> {
        self.base.as_ref()
    }
    pub fn has_base(&self) -> bool {
        self.base.is_some()
    }

    /// Opening the installed game directly starts an empty mod. An addon can
    /// itself be named pak01_dir.vpk, so the folders above matter.
    pub fn opened_game(&self) -> bool {
        is_game_pak(self.top.dir_path(), &std::env::current_dir().unwrap_or_default())
    }

    /// The game supplies its own unchanged files. Only compare at the same
    /// virtual path: a copy under a new name can be a required mod dependency.
    pub fn mod_files(&self, edits: BTreeMap<String, Vec<u8>>, only_edits: bool) -> Result<(PackedFiles, usize)> {
        self.mod_files_with(edits, only_edits, |_, _, _, _| false)
    }

    /// The caller can check format-specific equivalence for same-path overrides.
    /// The last argument distinguishes a pending edit from a bundled file.
    pub fn mod_files_with(
        &self,
        edits: BTreeMap<String, Vec<u8>>,
        only_edits: bool,
        skip: impl Fn(&VpkArchive, VpkEntry<'_>, &[u8], bool) -> bool,
    ) -> Result<(PackedFiles, usize)> {
        let direct = self.opened_game();
        let game = if direct { Some(self.top()) } else { self.base() };
        let is_default = |path: &str, data: &[u8], edited: bool| -> Result<bool> {
            let Some(game) = game else { return Ok(false) };
            let Some(entry) = game.get(path) else { return Ok(false) };
            if entry.size() == data.len() as u64 && entry.crc() == crate::crc32(data) && game.read(entry)? == data {
                return Ok(true);
            }
            Ok(skip(game, entry, data, edited))
        };

        let mut files = Vec::new();
        if !only_edits && !direct {
            for entry in self.top.entries() {
                // A reset to stock must also suppress the old mod override.
                if edits.contains_key(entry.path()) {
                    continue;
                }
                let data = self.top.read(entry)?;
                if !is_default(entry.path(), &data, false)? {
                    files.push((entry.path().to_owned(), data));
                }
            }
        }
        let existing = files.len();
        for (path, data) in edits {
            if !is_default(&path, &data, true)? {
                files.push((path, data));
            }
        }
        let changed = files.len() - existing;
        Ok((files, changed))
    }

    /// Same layers with a different (or no) game VPK under the opened one.
    pub fn with_base(self, base: Option<VpkArchive>) -> Self {
        Self::shared(self.top, base.map(Arc::new))
    }

    /// Number of distinct files in the merged view.
    pub fn total(&self) -> usize {
        self.top.entries().len() + self.base_only.len()
    }

    /// Files only the mod has / files filled in from the game.
    pub fn counts(&self) -> (usize, usize) {
        (self.top.entries().len(), self.base_only.len())
    }

    /// The winning copy of `path`: the mod's, else the game's.
    pub fn get(&self, path: &str) -> Option<(Origin, VpkEntry<'_>)> {
        if let Some(e) = self.top.get(path) {
            return Some((Origin::Mod, e));
        }
        self.base.as_ref()?.get(path).map(|e| (Origin::Game, e))
    }

    pub fn contains(&self, path: &str) -> bool {
        self.get(path).is_some()
    }

    pub fn origin(&self, path: &str) -> Option<Origin> {
        self.get(path).map(|(o, _)| o)
    }

    /// Every file in the merged view: the mod's first, then the game-only ones.
    pub fn entries(&self) -> impl Iterator<Item = (Origin, VpkEntry<'_>)> + '_ {
        let base = self.base.as_ref();
        self.top
            .entries()
            .iter()
            .map(|e| (Origin::Mod, e))
            .chain(self.base_only.iter().filter_map(move |&i| base.and_then(|b| b.entries().get(i)).map(|e| (Origin::Game, e))))
    }

    /// Case-insensitive substring search over merged paths.
    pub fn search<'a>(&'a self, query: &str) -> impl Iterator<Item = (Origin, VpkEntry<'a>)> + use<'a> {
        let top = self.top.search(query).map(|e| (Origin::Mod, e));
        let base: Vec<VpkEntry<'a>> = self.base.iter().flat_map(|b| b.search(query)).collect();
        top.chain(base.into_iter().filter(move |e| self.top.get(e.path()).is_none()).map(|e| (Origin::Game, e)))
    }

    /// One folder level of the merged view.
    pub fn read_dir(&self, dir: &str) -> LayeredListing<'_> {
        let top = self.top.read_dir(dir);
        let mut folders: BTreeMap<String, usize> = BTreeMap::new();
        for f in top.folders {
            *folders.entry(f.name).or_insert(0) += f.file_count;
        }
        let mut files: Vec<(Origin, VpkEntry<'_>)> = top.files.into_iter().map(|e| (Origin::Mod, e)).collect();
        if let Some(base) = &self.base {
            let tree = base.dir_tree();
            if let Some(node) = tree.find(base.table(), dir) {
                let seen: HashSet<&str> = files.iter().map(|(_, e)| e.path()).collect();
                let level = &tree.nodes[node as usize];
                let extra: Vec<VpkEntry<'_>> = level
                    .files
                    .iter()
                    .filter_map(|&i| base.entries().get(i as usize))
                    .filter(|e| self.top.get(e.path()).is_none() && !seen.contains(e.path()))
                    .collect();
                files.extend(extra.into_iter().map(|e| (Origin::Game, e)));
                for &k in &level.folders {
                    // counts of base-only files below each folder
                    let n = tree.nodes[k as usize].count - self.shadowed[k as usize];
                    if n > 0 {
                        *folders.entry(tree.name(base.table(), k).to_owned()).or_insert(0) += n as usize;
                    }
                }
            }
        }
        files.sort_by(|a, b| a.1.path().cmp(b.1.path()));
        LayeredListing { folders: folders.into_iter().map(|(name, file_count)| FolderInfo { name, file_count }).collect(), files }
    }

    /// Read the winning copy of `path`.
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        match (self.get(path), &self.base) {
            (Some((Origin::Mod, e)), _) => self.top.read(e),
            (Some((Origin::Game, e)), Some(base)) => base.read(e),
            _ => Err(not_in_archive(path)),
        }
    }

    /// Write the winning copy of `path` under `out_dir`, keeping folders.
    pub fn extract(&self, path: &str, out_dir: impl AsRef<Path>) -> Result<PathBuf> {
        match (self.get(path), &self.base) {
            (Some((Origin::Mod, e)), _) => self.top.extract(e, out_dir),
            (Some((Origin::Game, e)), Some(base)) => base.extract(e, out_dir),
            _ => Err(not_in_archive(path)),
        }
    }
}

fn not_in_archive(path: &str) -> VpkError {
    VpkError::Io(std::io::Error::new(std::io::ErrorKind::NotFound, format!("not in archive: {path}")))
}
