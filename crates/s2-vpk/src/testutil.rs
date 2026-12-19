//! Synthetic archives for tests.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::tree::ENTRY_TERMINATOR;
use crate::{crc32, EMBEDDED_ARCHIVE, VPK_SIGNATURE};

pub enum Loc {
    Embedded,
    Archive(u16),
}

pub struct TestFile {
    pub path: &'static str,
    pub data: Vec<u8>,
    pub loc: Loc,
    pub preload: usize,
}

pub fn tmp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("s2-vpk-test-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// ext -> dir -> [(name, entry bytes)]
type Groups = BTreeMap<String, BTreeMap<String, Vec<(String, Vec<u8>)>>>;

/// Build a v2 VPK set named `pak01_dir.vpk` (+ `pak01_000.vpk`) inside `dir`.
pub fn build(dir: &Path, files: &[TestFile], version: u32) -> PathBuf {
    let mut embedded = Vec::new();
    let mut archive0 = Vec::new();
    let mut groups: Groups = BTreeMap::new();

    for f in files {
        let (stem, ext) = f.path.rsplit_once('.').unwrap_or((f.path, ""));
        let (d, name) = stem.rsplit_once('/').unwrap_or(("", stem));
        let ext = if ext.is_empty() { " ".to_string() } else { ext.to_string() };
        let d = if d.is_empty() { " ".to_string() } else { d.to_string() };

        let preload = &f.data[..f.preload];
        let rest = &f.data[f.preload..];
        let (idx, offset) = match f.loc {
            Loc::Embedded => (EMBEDDED_ARCHIVE, embedded.len()),
            Loc::Archive(i) => {
                assert_eq!(i, 0);
                (i, archive0.len())
            }
        };
        match f.loc {
            Loc::Embedded => embedded.extend_from_slice(rest),
            Loc::Archive(_) => archive0.extend_from_slice(rest),
        }

        let mut e = Vec::new();
        e.extend_from_slice(&crc32(&f.data).to_le_bytes());
        e.extend_from_slice(&(preload.len() as u16).to_le_bytes());
        e.extend_from_slice(&idx.to_le_bytes());
        e.extend_from_slice(&(offset as u32).to_le_bytes());
        e.extend_from_slice(&(rest.len() as u32).to_le_bytes());
        e.extend_from_slice(&ENTRY_TERMINATOR.to_le_bytes());
        e.extend_from_slice(preload);
        groups.entry(ext).or_default().entry(d).or_default().push((name.to_string(), e));
    }

    let mut tree = Vec::new();
    let cs = |t: &mut Vec<u8>, s: &str| {
        t.extend_from_slice(s.as_bytes());
        t.push(0);
    };
    for (ext, dirs) in &groups {
        cs(&mut tree, ext);
        for (d, names) in dirs {
            cs(&mut tree, d);
            for (name, e) in names {
                cs(&mut tree, name);
                tree.extend_from_slice(e);
            }
            tree.push(0);
        }
        tree.push(0);
    }
    tree.push(0);

    let mut out = Vec::new();
    out.extend_from_slice(&VPK_SIGNATURE.to_le_bytes());
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&(tree.len() as u32).to_le_bytes());
    if version == 2 {
        out.extend_from_slice(&(embedded.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0u8; 12]);
    }
    out.extend_from_slice(&tree);
    out.extend_from_slice(&embedded);

    let dir_path = dir.join("pak01_dir.vpk");
    std::fs::write(&dir_path, out).unwrap();
    if !archive0.is_empty() {
        std::fs::write(dir.join("pak01_000.vpk"), archive0).unwrap();
    }
    dir_path
}

pub fn sample() -> Vec<TestFile> {
    vec![
        TestFile { path: "sounds/vo/abrams/hello.vsnd_c", data: b"HELLO-AUDIO".to_vec(), loc: Loc::Archive(0), preload: 0 },
        TestFile { path: "sounds/vo/abrams/bye.vsnd_c", data: b"BYE-AUDIO!!".to_vec(), loc: Loc::Embedded, preload: 0 },
        TestFile { path: "particles/ult.vpcf_c", data: b"PRELOADbody".to_vec(), loc: Loc::Archive(0), preload: 7 },
        TestFile { path: "readme", data: b"no extension".to_vec(), loc: Loc::Embedded, preload: 0 },
    ]
}

pub fn tf(path: &'static str, data: &[u8]) -> TestFile {
    TestFile { path, data: data.to_vec(), loc: Loc::Embedded, preload: 0 }
}

/// A v1 `pak01_dir.vpk` whose tree holds one entry per `(name, archive, offset, length)`, no preload.
pub fn raw_v1(dir: &Path, entries: &[(&str, u16, u32, u32)]) -> PathBuf {
    let mut t = b" \0 \0".to_vec();
    for (name, archive, offset, length) in entries {
        t.extend_from_slice(name.as_bytes());
        t.push(0);
        t.extend_from_slice(&[0; 4]);
        t.extend_from_slice(&0u16.to_le_bytes());
        t.extend_from_slice(&archive.to_le_bytes());
        t.extend_from_slice(&offset.to_le_bytes());
        t.extend_from_slice(&length.to_le_bytes());
        t.extend_from_slice(&ENTRY_TERMINATOR.to_le_bytes());
    }
    t.extend_from_slice(&[0, 0, 0]);
    let mut f = Vec::new();
    f.extend_from_slice(&VPK_SIGNATURE.to_le_bytes());
    f.extend_from_slice(&1u32.to_le_bytes());
    f.extend_from_slice(&(t.len() as u32).to_le_bytes());
    f.extend_from_slice(&t);
    let p = dir.join("pak01_dir.vpk");
    std::fs::write(&p, f).unwrap();
    p
}
