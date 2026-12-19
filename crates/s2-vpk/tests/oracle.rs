//! The folder tree and search index against the old full-scan versions.

use std::collections::{BTreeMap, HashSet};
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

/// Every folder of the archive, depth first.
fn all_folders(v: &VpkArchive, dir: &str, out: &mut Vec<String>) {
    for f in v.read_dir(dir).folders {
        let child = if dir.is_empty() { f.name } else { format!("{dir}/{}", f.name) };
        out.push(child.clone());
        all_folders(v, &child, out);
    }
}

#[test]
#[ignore = "reads the installed game"]
fn pak01_matches_the_full_scan() {
    let Some(corpus) = s2_testkit::Corpus::open() else { return };
    let v = VpkArchive::open(corpus.install().game_vpk()).unwrap();
    let mut folders = vec![String::new()];
    all_folders(&v, "", &mut folders);
    let mut report = s2_testkit::Report::default();
    for d in folders.iter().step_by(37).chain(std::iter::once(&"particles/abilities".to_owned())) {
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
    report.print();
    report.assert_all_pass();
}
