//! Corpus tests: walk the installed game's VPKs and count what passes and fails.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use dl_game::GameInstall;
use s2_vpk::VpkArchive;

pub struct Corpus {
    install: GameInstall,
}

impl Corpus {
    /// `DEADLOCK_GAME_DIR` (the install root), else the discovered install. `None` means skip the test.
    pub fn open() -> Option<Self> {
        Self::from_setting(std::env::var_os("DEADLOCK_GAME_DIR").as_deref())
    }

    // A set, non-empty value must work: an install root or a Steam root.
    fn from_setting(value: Option<&OsStr>) -> Option<Self> {
        let found = match value.filter(|v| !v.is_empty()) {
            Some(dir) => {
                let dir = PathBuf::from(dir);
                let install = GameInstall::at(&dir).or_else(|_| GameInstall::in_steam(&dir));
                Some(install.unwrap_or_else(|e| panic!("DEADLOCK_GAME_DIR={}: {e}", dir.display())))
            }
            None => GameInstall::discover().ok(),
        };
        if found.is_none() {
            eprintln!("skipped: no Deadlock install (set DEADLOCK_GAME_DIR)");
        }
        found.map(Self::at)
    }

    pub fn at(install: GameInstall) -> Self {
        Self { install }
    }

    pub fn install(&self) -> &GameInstall {
        &self.install
    }

    /// `citadel/pak01_dir.vpk` and `core/pak01_dir.vpk`, those that exist.
    pub fn archives(&self) -> Vec<PathBuf> {
        [self.install.game_vpk(), self.install.core_vpk()].into_iter().filter(|p| p.is_file()).collect()
    }

    /// Calls `f` for every entry `filter` selects, archive by archive, extension by extension, in path order.
    /// Panics after the walk if any archive or entry could not be read.
    pub fn for_each(&self, filter: &Filter, mut f: impl FnMut(&Item<'_>)) {
        let mut failures: Vec<String> = Vec::new();
        for archive in self.archives() {
            let vpk = match VpkArchive::open(&archive) {
                Ok(v) => v,
                Err(e) => {
                    failures.push(format!("{}: {e}", archive.display()));
                    continue;
                }
            };
            let mut by_ext: BTreeMap<&str, Vec<s2_vpk::VpkEntry<'_>>> = BTreeMap::new();
            for e in vpk.entries() {
                if filter.wants(e.extension()) {
                    by_ext.entry(e.extension()).or_default().push(e);
                }
            }
            for (ext, mut entries) in by_ext {
                entries.sort_by(|a, b| a.path().cmp(b.path()));
                let picked = entries.into_iter().step_by(filter.every_nth.max(1)).take(filter.max_per_extension.unwrap_or(usize::MAX));
                for e in picked {
                    match vpk.read_verified(e) {
                        Ok(bytes) => f(&Item { archive: &archive, path: e.path(), extension: ext, bytes: &bytes }),
                        Err(err) => failures.push(format!("{}: {}: {err}", archive.display(), e.path())),
                    }
                }
            }
        }
        assert_read(&failures);
    }

    /// Like [`Corpus::for_each`] for the files on disk under the install's `game` folder: `archive` is that
    /// folder and `path` is relative to it, with `/`. Files without an extension count as extension `""`.
    /// A link to a folder inside `game` is followed; a file reachable twice is visited once, by its real path.
    /// A broken link, a folder link that leaves `game` or has a name that is not UTF-8, and a file that could be selected
    /// but has a name that is not UTF-8 are reported with the unreadable entries.
    pub fn for_each_loose(&self, filter: &Filter, mut f: impl FnMut(&Item<'_>)) {
        let game = self.install.root().join("game");
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let root = real(&game);
        let mut failures: Vec<String> = Vec::new();
        // By real path: whether the file was reached through a link, and its path under `game`.
        let mut files: HashMap<PathBuf, (bool, String)> = HashMap::new();
        let mut dirs = vec![(game.clone(), false)];
        let mut linked_dirs: Vec<PathBuf> = Vec::new();
        // Folders already walked, by their real path, so links cannot loop or repeat a folder.
        let mut walked = HashSet::new();
        // Real folders go first, so a file is found by its own path before a link's.
        while let Some((dir, via_link)) = dirs.pop().or_else(|| linked_dirs.pop().map(|d| (d, true))) {
            if !walked.insert(real(&dir)) {
                continue;
            }
            let entries = match std::fs::read_dir(&dir) {
                Ok(e) => e,
                Err(e) => {
                    failures.push(format!("{}: {e}", dir.display()));
                    continue;
                }
            };
            for entry in entries {
                let (path, kind) = match entry.and_then(|e| Ok((e.path(), e.file_type()?))) {
                    Ok(x) => x,
                    Err(e) => {
                        failures.push(format!("{}: {e}", dir.display()));
                        continue;
                    }
                };
                if kind.is_dir() {
                    dirs.push((path, via_link));
                    continue;
                }
                if kind.is_symlink() {
                    match std::fs::metadata(&path) {
                        Ok(m) if m.is_dir() => {
                            if path.to_str().is_none() {
                                failures.push(format!("{}: folder link with a name that is not valid UTF-8", path.display()));
                            } else if !real(&path).starts_with(&root) {
                                failures.push(format!("{}: folder link leaves the install", path.display()));
                            } else {
                                linked_dirs.push(path);
                            }
                            continue;
                        }
                        Ok(_) => {}
                        Err(e) => {
                            failures.push(format!("{}: broken link: {e}", path.display()));
                            continue;
                        }
                    }
                }
                let ext = match path.extension() {
                    None => Some(""),
                    Some(e) => e.to_str(),
                };
                // A name that is not UTF-8 is reported when the filter could have picked the file.
                if !ext.map_or(filter.extensions.is_empty(), |e| filter.wants(e)) {
                    continue;
                }
                if !kind.is_file() && !kind.is_symlink() {
                    failures.push(format!("{}: neither a file nor a link", path.display()));
                    continue;
                }
                let Some(rel) = path.strip_prefix(&game).ok().and_then(Path::to_str) else {
                    failures.push(format!("{}: not valid UTF-8", path.display()));
                    continue;
                };
                let entry = (via_link || kind.is_symlink(), rel.replace('\\', "/"));
                match files.entry(real(&path)) {
                    Entry::Vacant(v) => {
                        v.insert(entry);
                    }
                    Entry::Occupied(mut o) => {
                        if entry < *o.get() {
                            o.insert(entry);
                        }
                    }
                }
            }
        }
        let mut by_ext: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (_, rel) in files.into_values() {
            let ext = Path::new(&rel).extension().and_then(OsStr::to_str).unwrap_or_default().to_ascii_lowercase();
            by_ext.entry(ext).or_default().push(rel);
        }
        for (ext, mut paths) in by_ext {
            paths.sort();
            for rel in paths.into_iter().step_by(filter.every_nth.max(1)).take(filter.max_per_extension.unwrap_or(usize::MAX)) {
                match std::fs::read(game.join(&rel)) {
                    Ok(bytes) => f(&Item { archive: &game, path: &rel, extension: &ext, bytes: &bytes }),
                    Err(e) => failures.push(format!("{}: {rel}: {e}", game.display())),
                }
            }
        }
        assert_read(&failures);
    }
}

// Panics listing the first few failures, if any.
fn assert_read(failures: &[String]) {
    const SHOWN: usize = 10;
    assert!(
        failures.is_empty(),
        "{} entries could not be read (showing up to {SHOWN}):\n{}",
        failures.len(),
        failures.iter().take(SHOWN).map(String::as_str).collect::<Vec<_>>().join("\n")
    );
}

/// Which entries to visit. Empty `extensions` = all (a leading dot is ignored); `every_nth` 0 or 1 = every entry.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub extensions: Vec<String>,
    pub every_nth: usize,
    pub max_per_extension: Option<usize>,
}

impl Filter {
    fn wants(&self, ext: &str) -> bool {
        self.extensions.is_empty() || self.extensions.iter().any(|x| x.trim_start_matches('.').eq_ignore_ascii_case(ext))
    }
}

pub struct Item<'a> {
    pub archive: &'a Path,
    pub path: &'a str,
    pub extension: &'a str,
    pub bytes: &'a [u8],
}
const EXAMPLES: usize = 5;

fn in_group(group: &str, prefix: &str) -> bool {
    prefix.is_empty() || group == prefix || group.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/'))
}

/// Pass and fail counts per group (`vpcf_c/v4/lz4`), and failures by reason.
#[derive(Default)]
pub struct Report {
    groups: BTreeMap<String, (usize, usize)>,
    reasons: BTreeMap<String, (usize, Vec<String>)>,
}

impl Report {
    pub fn pass(&mut self, group: &str) {
        self.groups.entry(group.to_owned()).or_default().0 += 1;
    }

    pub fn fail(&mut self, group: &str, path: &str, reason: &str) {
        self.groups.entry(group.to_owned()).or_default().1 += 1;
        let r = self.reasons.entry(format!("{group}: {reason}")).or_default();
        r.0 += 1;
        if r.1.len() < EXAMPLES {
            r.1.push(path.to_owned());
        }
    }

    pub fn passed(&self) -> usize {
        self.groups.values().map(|g| g.0).sum()
    }

    pub fn failed(&self) -> usize {
        self.groups.values().map(|g| g.1).sum()
    }

    pub fn print(&self) {
        println!("{}", self.table());
    }

    pub fn assert_all_pass(&self) {
        assert!(self.failed() == 0, "{} failed\n{}", self.failed(), self.table());
        assert!(self.passed() > 0, "no items were checked\n{}", self.table());
    }

    /// Panics if the groups named `group_prefix` or under it (`prefix/...`; empty = all) pass less than `rate` (0..=1), or are empty.
    pub fn assert_rate_at_least(&self, group_prefix: &str, rate: f64) {
        let (pass, fail) = self.groups.iter().filter(|(g, _)| in_group(g, group_prefix)).fold((0, 0), |(p, f), (_, c)| (p + c.0, f + c.1));
        assert!(pass + fail > 0, "no items in groups {group_prefix:?}\n{}", self.table());
        let got = pass as f64 / (pass + fail) as f64;
        assert!(got >= rate, "{group_prefix:?}: {:.2}% < {:.2}%\n{}", got * 100.0, rate * 100.0, self.table());
    }

    fn table(&self) -> String {
        let mut out = format!("{:<40} {:>8} {:>8} {:>8}\n", "group", "pass", "fail", "rate");
        let row = |name: &str, p: usize, f: usize| format!("{name:<40} {p:>8} {f:>8} {:>7.2}%\n", 100.0 * p as f64 / (p + f).max(1) as f64);
        for (g, &(p, f)) in &self.groups {
            out += &row(g, p, f);
        }
        out += &row("total", self.passed(), self.failed());
        let mut reasons: Vec<_> = self.reasons.iter().collect();
        reasons.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(b.0)));
        if !reasons.is_empty() {
            out += "\nfailures by reason:\n";
        }
        for (reason, (n, examples)) in reasons {
            out += &format!("{n:>8}  {reason}\n");
            for e in examples {
                out += &format!("          {e}\n");
            }
        }
        out
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_per_group_and_in_total() {
        let mut r = Report::default();
        r.pass("vpcf_c/v4/lz4");
        r.pass("vpcf_c/v4/lz4");
        r.pass("vpcf_c/v5/lz4");
        r.fail("vmdl_c/v4/lz4", "models/a.vmdl_c", "blob size mismatch");
        assert_eq!((r.passed(), r.failed()), (3, 1));
        r.assert_rate_at_least("vpcf_c", 1.0);
        r.assert_rate_at_least("", 0.75);
        let t = r.table();
        assert!(t.contains("vmdl_c/v4/lz4"), "{t}");
        assert!(t.contains("       1  vmdl_c/v4/lz4: blob size mismatch\n          models/a.vmdl_c\n"), "{t}");
    }

    #[test]
    fn keeps_five_examples_per_reason_and_sorts_reasons_by_count() {
        let mut r = Report::default();
        for i in 0..7 {
            r.fail("vmat_c", &format!("m{i}.vmat_c"), "bad");
        }
        r.fail("vmat_c", "z.vmat_c", "rare");
        let t = r.table();
        assert!(t.contains("m4.vmat_c") && !t.contains("m5.vmat_c"), "{t}");
        assert!(t.find("vmat_c: bad").unwrap() < t.find("vmat_c: rare").unwrap(), "{t}");
    }

    #[test]
    #[should_panic(expected = "8 failed")]
    fn assert_all_pass_panics_with_the_table() {
        let mut r = Report::default();
        r.pass("a");
        for _ in 0..8 {
            r.fail("a", "p", "x");
        }
        r.assert_all_pass();
    }

    #[test]
    #[should_panic(expected = "50.00% < 60.00%")]
    fn rate_below_threshold_panics() {
        let mut r = Report::default();
        r.pass("a");
        r.fail("a", "p", "x");
        r.assert_rate_at_least("a", 0.6);
    }

    #[test]
    #[should_panic(expected = "no items")]
    fn empty_group_is_not_a_pass() {
        Report::default().assert_rate_at_least("vpcf_c", 0.0);
    }

    #[test]
    #[should_panic(expected = "no items were checked")]
    fn assert_all_pass_rejects_an_empty_report() {
        Report::default().assert_all_pass();
    }

    #[test]
    fn assert_all_pass_accepts_passes_only() {
        let mut r = Report::default();
        r.pass("a");
        r.assert_all_pass();
    }

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("s2-testkit-unit-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn fake_install(root: &Path) {
        let pak = root.join("game/citadel/pak01_dir.vpk");
        std::fs::create_dir_all(pak.parent().unwrap()).unwrap();
        std::fs::write(pak, b"x").unwrap();
    }

    #[test]
    fn setting_accepts_an_install_root() {
        let root = tmp_dir("setting-root");
        fake_install(&root);
        let found = Corpus::from_setting(Some(root.as_os_str())).unwrap();
        assert_eq!(found.install().root(), root.as_path());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn setting_accepts_a_steam_root() {
        let steam = tmp_dir("setting-steam");
        fake_install(&steam.join("steamapps/common/Deadlock"));
        let found = Corpus::from_setting(Some(steam.as_os_str())).unwrap();
        assert_eq!(found.install().root(), steam.join("steamapps").join("common").join("Deadlock").as_path());
        std::fs::remove_dir_all(steam).ok();
    }

    #[test]
    #[should_panic(expected = "DEADLOCK_GAME_DIR")]
    fn setting_to_a_wrong_path_panics_naming_the_variable() {
        let nowhere = tmp_dir("setting-wrong").join("nope");
        let _ = Corpus::from_setting(Some(nowhere.as_os_str()));
    }

    #[test]
    fn setting_unset_or_empty_does_not_panic() {
        let _ = Corpus::from_setting(None);
        let _ = Corpus::from_setting(Some(std::ffi::OsStr::new("")));
    }

    #[test]
    fn extension_filter_ignores_a_leading_dot() {
        let f = Filter { extensions: vec![".vpcf_c".into()], ..Filter::default() };
        assert!(f.wants("vpcf_c") && f.wants("VPCF_C") && !f.wants("vmdl_c"));
    }

    #[test]
    fn rate_prefix_matches_whole_groups_only() {
        let mut r = Report::default();
        r.pass("vpcf_c/v4/lz4");
        r.pass("vpcf_c");
        r.fail("vpcf_c2/v4/lz4", "p", "x");
        r.assert_rate_at_least("vpcf_c", 1.0);
        r.assert_rate_at_least("vpcf_c/v4", 1.0);
    }

    #[test]
    #[should_panic(expected = "no items in groups")]
    fn rate_prefix_does_not_match_half_a_name() {
        let mut r = Report::default();
        r.pass("vpcf_c2/v4/lz4");
        r.assert_rate_at_least("vpcf_c", 0.0);
    }

    #[test]
    #[should_panic(expected = "3 failed")]
    fn assert_all_pass_with_only_failures_reports_failures() {
        let mut r = Report::default();
        for _ in 0..3 {
            r.fail("a", "p", "x");
        }
        r.assert_all_pass();
    }
}
