//! The folder tree and search index against the old full-scan versions.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

use s2_vpk::{write_vpk, FolderInfo, Layers, Origin, VpkArchive};

/// The O(N) `read_dir` from before the folder tree.
fn old_read_dir(v: &VpkArchive, dir: &str) -> (Vec<FolderInfo>, Vec<String>) {
    let dir = dir.trim_matches('/');
    let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let mut folders: BTreeMap<&str, usize> = BTreeMap::new();
    let mut files: Vec<&str> = Vec::new();
    for e in v.entries() {
        let Some(rest) = e.path().strip_prefix(prefix.as_str()) else { continue };
        match rest.split_once('/') {
            Some((name, _)) => *folders.entry(name).or_insert(0) += 1,
            None => files.push(e.path()),
        }
    }
    files.sort();
    (folders.into_iter().map(|(name, file_count)| FolderInfo { name: name.to_owned(), file_count }).collect(), files.into_iter().map(str::to_owned).collect())
}

/// The O(N) `search` from before the lowercase index.
fn old_search(v: &VpkArchive, query: &str) -> Vec<String> {
    let q = query.to_lowercase();
    v.entries().iter().filter(|e| q.is_empty() || e.path().to_lowercase().contains(&q)).map(|e| e.path().to_owned()).collect()
}

/// The O(N) `Layers::read_dir` from before the folder tree.
fn old_layers_read_dir(top: &VpkArchive, base: &VpkArchive, dir: &str) -> (Vec<FolderInfo>, Vec<(Origin, String)>) {
    let (tf, tfiles) = old_read_dir(top, dir);
    let mut folders: BTreeMap<String, usize> = tf.into_iter().map(|f| (f.name, f.file_count)).collect();
    let mut files: Vec<(Origin, String)> = tfiles.into_iter().map(|p| (Origin::Mod, p)).collect();
    let seen: HashSet<String> = files.iter().map(|f| f.1.clone()).collect();
    let d = dir.trim_matches('/');
    let prefix = if d.is_empty() { String::new() } else { format!("{d}/") };
    for e in base.entries().iter().filter(|e| top.get(e.path()).is_none()) {
        let Some(rest) = e.path().strip_prefix(prefix.as_str()) else { continue };
        match rest.split_once('/') {
            Some((name, _)) => *folders.entry(name.to_owned()).or_insert(0) += 1,
            None if !seen.contains(e.path()) => files.push((Origin::Game, e.path().to_owned())),
            None => {}
        }
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));
    (folders.into_iter().map(|(name, file_count)| FolderInfo { name, file_count }).collect(), files)
}

fn new_read_dir(v: &VpkArchive, dir: &str) -> (Vec<FolderInfo>, Vec<String>) {
    let l = v.read_dir(dir);
    (l.folders, l.files.iter().map(|e| e.path().to_owned()).collect())
}

fn archive(tag: &str, paths: &[&str]) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("s2-vpk-oracle-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let out = dir.join("pak01_dir.vpk");
    let files: Vec<(String, Vec<u8>)> = paths.iter().map(|p| (p.to_string(), p.as_bytes().to_vec())).collect();
    if let Err(e) = write_vpk(&out, &files) {
        panic!("{e}");
    }
    (dir, out)
}

const PATHS: &[&str] = &[
    "readme",
    "top.txt",
    "sounds/vo/abrams/hello.vsnd_c",
    "sounds/vo/abrams/bye.vsnd_c",
    "sounds/vo/haze/a.vsnd_c",
    "sound/x.txt",
    "sounds-extra/y.txt",
    "particles/abilities/a-b.vpcf_c",
    "particles/abilities/a.vpcf_c",
    "particles/abilities/a_b.vpcf_c",
    "particles/abilities/deep/er/z.vpcf_c",
    "ui/\u{c4}rger.txt",
    "ui/\u{e4}.txt",
];

const DIRS: &[&str] =
    &["", "/", "sounds", "sounds/", "/sounds/vo", "sounds/vo/abrams", "sound", "particles/abilities", "particles/abilities/deep", "nope", "ui", "sounds//vo"];

const QUERIES: &[&str] = &["", "ABRAMS", "vo/", "a", ".vpcf_c", "s/vo/h", "\u{e4}", "\u{c4}RGER", "zzz", "txtsounds"];

#[test]
fn read_dir_matches_the_full_scan() {
    let (dir, out) = archive("dirs", PATHS);
    let v = VpkArchive::open(&out).unwrap();
    for d in DIRS {
        assert_eq!(new_read_dir(&v, d), old_read_dir(&v, d), "{d:?}");
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn search_matches_the_full_scan() {
    let (dir, out) = archive("search", PATHS);
    let v = VpkArchive::open(&out).unwrap();
    for q in QUERIES {
        let new: Vec<String> = v.search(q).map(|e| e.path().to_owned()).collect();
        assert_eq!(new, old_search(&v, q), "{q:?}");
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn layered_read_dir_matches_the_full_scan() {
    let (dir_a, base) = archive("layers-base", PATHS);
    let (dir_b, top) = archive("layers-top", &["sounds/vo/abrams/hello.vsnd_c", "sounds/vo/new/n.vsnd_c", "particles/abilities/a.vpcf_c", "extra.txt"]);
    let l = Layers::new(VpkArchive::open(&top).unwrap(), Some(VpkArchive::open(&base).unwrap()));
    let (t, b) = (VpkArchive::open(&top).unwrap(), VpkArchive::open(&base).unwrap());
    for d in DIRS {
        let got = l.read_dir(d);
        let got = (got.folders, got.files.iter().map(|(o, e)| (*o, e.path().to_owned())).collect::<Vec<_>>());
        assert_eq!(got, old_layers_read_dir(&t, &b, d), "{d:?}");
    }
    let old: Vec<(Origin, String)> = l.entries().filter(|(_, e)| e.path().contains("vo/")).map(|(o, e)| (o, e.path().to_owned())).collect();
    let new: Vec<(Origin, String)> = l.search("VO/").map(|(o, e)| (o, e.path().to_owned())).collect();
    assert_eq!(new, old);
    std::fs::remove_dir_all(dir_a).ok();
    std::fs::remove_dir_all(dir_b).ok();
}

/// A v1 archive written byte by byte, so paths the writer refuses (backslashes, duplicates) can be tested.
fn raw_archive(tag: &str, paths: &[&str]) -> (PathBuf, PathBuf) {
    type Dirs<'a> = Vec<(&'a str, Vec<&'a str>)>;
    let mut groups: Vec<(&str, Dirs)> = Vec::new();
    for p in paths {
        let (folder, file) = p.rsplit_once('/').unwrap_or(("", p));
        let (name, ext) = file.rsplit_once('.').unwrap_or((file, ""));
        let (folder, ext) = (if folder.is_empty() { " " } else { folder }, if ext.is_empty() { " " } else { ext });
        let gi = groups.iter().position(|g| g.0 == ext).unwrap_or_else(|| {
            groups.push((ext, Vec::new()));
            groups.len() - 1
        });
        let dirs = &mut groups[gi].1;
        let di = dirs.iter().position(|d| d.0 == folder).unwrap_or_else(|| {
            dirs.push((folder, Vec::new()));
            dirs.len() - 1
        });
        dirs[di].1.push(name);
    }
    let mut tree = Vec::new();
    let cs = |t: &mut Vec<u8>, s: &str| {
        t.extend_from_slice(s.as_bytes());
        t.push(0);
    };
    for (ext, dirs) in &groups {
        cs(&mut tree, ext);
        for (folder, names) in dirs {
            cs(&mut tree, folder);
            for name in names {
                cs(&mut tree, name);
                tree.extend_from_slice(&[0; 6]);
                tree.extend_from_slice(&0x7FFFu16.to_le_bytes());
                tree.extend_from_slice(&[0; 8]);
                tree.extend_from_slice(&0xFFFFu16.to_le_bytes());
            }
            tree.push(0);
        }
        tree.push(0);
    }
    tree.push(0);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0x55AA1234u32.to_le_bytes());
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&(tree.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&tree);
    let dir = std::env::temp_dir().join(format!("s2-vpk-oracle-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let out = dir.join("pak01_dir.vpk");
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&out, bytes)) {
        panic!("{e}");
    }
    (dir, out)
}

const ODD_PATHS: &[&str] = &[
    "readme",
    "x/same",
    "x/same/inner.txt",
    "x/same/deeper/z.txt",
    "Sounds/Vo/a.txt",
    "sounds/vo/b.txt",
    "sounds/VO/c.txt",
    "bs\\dir/file.txt",
    "back\\slash.txt",
    "dup/one.txt",
    "dup/one.txt",
    "dup/two.txt",
];

const ODD_DIRS: &[&str] = &[
    "",
    "readme",
    "readme/x",
    "x",
    "x/same",
    "x/same/deeper",
    "x/same/inner.txt",
    "Sounds",
    "sounds",
    "SOUNDS",
    "sounds/vo",
    "sounds/VO",
    "Sounds/Vo",
    "sounds\\vo",
    "bs\\dir",
    "bs",
    "back\\slash.txt",
    "dup",
    "dup/one.txt",
];

#[test]
fn odd_paths_match_the_full_scan() {
    let (dir, out) = raw_archive("odd", ODD_PATHS);
    let v = VpkArchive::open(&out).unwrap();
    assert_eq!(v.entries().len(), ODD_PATHS.len());
    for d in ODD_DIRS {
        assert_eq!(new_read_dir(&v, d), old_read_dir(&v, d), "{d:?}");
    }
    for q in ["", "SAME", "same/", "\\", "one.txt", "vo/"] {
        let new: Vec<String> = v.search(q).map(|e| e.path().to_owned()).collect();
        assert_eq!(new, old_search(&v, q), "{q:?}");
    }
    std::fs::remove_dir_all(dir).ok();
}

fn layered(l: &Layers, dir: &str) -> (Vec<FolderInfo>, Vec<(Origin, String)>) {
    let got = l.read_dir(dir);
    (got.folders, got.files.iter().map(|(o, e)| (*o, e.path().to_owned())).collect())
}

#[test]
fn layers_with_a_fully_shadowed_folder_match_the_full_scan() {
    let (dir_a, base) = raw_archive("shadow-base", &["g/only/a.txt", "g/only/b.txt", "g/other/c.txt", "keep/x.txt", "top.txt"]);
    let (dir_b, top) = raw_archive("shadow-top", &["g/only/a.txt", "g/only/b.txt", "extra/e.txt"]);
    let l = Layers::new(VpkArchive::open(&top).unwrap(), Some(VpkArchive::open(&base).unwrap()));
    let (t, b) = (VpkArchive::open(&top).unwrap(), VpkArchive::open(&base).unwrap());
    for d in ["", "g", "g/only", "g/other", "keep", "extra", "nope"] {
        assert_eq!(layered(&l, d), old_layers_read_dir(&t, &b, d), "{d:?}");
    }
    std::fs::remove_dir_all(dir_a).ok();
    std::fs::remove_dir_all(dir_b).ok();
}

#[test]
fn layers_without_a_base_match_the_full_scan() {
    let (dir, top) = raw_archive("nobase", PATHS);
    let l = Layers::new(VpkArchive::open(&top).unwrap(), None);
    let t = VpkArchive::open(&top).unwrap();
    for d in DIRS {
        let (folders, files) = old_read_dir(&t, d);
        assert_eq!(layered(&l, d), (folders, files.into_iter().map(|p| (Origin::Mod, p)).collect()), "{d:?}");
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn layers_with_odd_paths_match_the_full_scan() {
    let (dir_a, base) = raw_archive("odd-base", ODD_PATHS);
    let (dir_b, top) = raw_archive("odd-top", &["x/same", "Sounds/Vo/a.txt", "dup/one.txt", "x/same/inner.txt"]);
    let l = Layers::new(VpkArchive::open(&top).unwrap(), Some(VpkArchive::open(&base).unwrap()));
    let (t, b) = (VpkArchive::open(&top).unwrap(), VpkArchive::open(&base).unwrap());
    for d in ODD_DIRS {
        assert_eq!(layered(&l, d), old_layers_read_dir(&t, &b, d), "{d:?}");
    }
    std::fs::remove_dir_all(dir_a).ok();
    std::fs::remove_dir_all(dir_b).ok();
}

/// Every folder, from the entry paths alone: each prefix of each entry's directory, plus the root.
fn folders_of_paths(v: &VpkArchive) -> BTreeSet<String> {
    let mut folders = BTreeSet::from([String::new()]);
    for e in v.entries() {
        let mut rest = e.path();
        let mut end = 0;
        while let Some(cut) = rest.find('/') {
            end += cut;
            folders.insert(e.path()[..end].to_owned());
            end += 1;
            rest = &rest[cut + 1..];
        }
    }
    folders
}

#[test]
#[ignore = "reads the installed game"]
fn pak01_matches_the_full_scan() {
    let Some(corpus) = s2_testkit::Corpus::open() else { return };
    let v = VpkArchive::open(corpus.install().game_vpk()).unwrap();
    let folders = folders_of_paths(&v);
    println!("{} folders", folders.len());
    let started = std::time::Instant::now();
    let mut report = s2_testkit::Report::default();
    for d in &folders {
        if new_read_dir(&v, d) == old_read_dir(&v, d) {
            report.pass("read_dir");
        } else {
            report.fail("read_dir", d, "differs from the full scan");
        }
    }
    for q in ["abrams", "VPCF", "/", "", "hero.vnmgraph+", "zzz_nope"] {
        let new: Vec<String> = v.search(q).map(|e| e.path().to_owned()).collect();
        if new == old_search(&v, q) {
            report.pass("search");
        } else {
            report.fail("search", q, "differs from the full scan");
        }
    }
    println!("full scan of {} folders took {:.1?}", folders.len(), started.elapsed());
    report.print();
    report.assert_all_pass();
}
