//! The generated schema table against the installed game's binaries: run after every game update.
//!
//! cargo test -p s2-particle --features schema --test drift -- --ignored --nocapture
#![cfg(feature = "schema")]

use std::collections::BTreeSet;
use std::path::PathBuf;

use s2_particle::schema::{schema, VERIFIED_GAME_BUILD};
use s2_particle::{Format, LATEST};
use s2_testkit::Corpus;

fn binary(name: &str) -> Option<Vec<u8>> {
    let corpus = Corpus::open()?;
    let path: PathBuf = corpus.install().root().join("game/bin/win64").join(name);
    Some(std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
}

/// Every run of printable ASCII that ends in a NUL byte.
fn strings(bytes: &[u8]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut start = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if b == 0 && i > start {
            if let Ok(s) = std::str::from_utf8(&bytes[start..i]) {
                out.insert(s.to_owned());
            }
        }
        if !(0x20..0x7f).contains(&b) {
            start = i + 1;
        }
    }
    out
}

#[test]
#[ignore = "reads the installed game"]
fn every_table_name_is_a_string_in_particles_dll() {
    let Some(dll) = binary("particles.dll") else { return };
    let found = strings(&dll);
    let s = schema();
    let mut missing = Vec::new();
    let mut names = 0usize;
    for c in s.classes {
        names += 1;
        if !found.contains(c.name) {
            missing.push(c.name.to_owned());
        }
        for f in c.fields {
            names += 1;
            if !found.contains(f.name) {
                missing.push(format!("{}.{}", c.name, f.name));
            }
        }
    }
    // Enums named from other modules are registered by their own binaries.
    for e in s.enums.iter().filter(|e| found.contains(e.name)) {
        for (v, _) in e.values {
            names += 1;
            if !found.contains(*v) {
                missing.push(format!("{}::{v}", e.name));
            }
        }
    }
    let ops = |n: &&str| n.starts_with("C_OP_") || n.starts_with("C_INIT_");
    let in_dll: BTreeSet<&str> = found.iter().map(String::as_str).filter(ops).collect();
    let in_table: BTreeSet<&str> = s.classes.iter().map(|c| c.name).filter(ops).collect();
    println!("build {}: {names} names checked, {} function class names in the DLL, {} in the table", s.build, in_dll.len(), in_table.len());
    println!("only in the DLL: {:?}", in_dll.difference(&in_table).collect::<Vec<_>>());
    println!("only in the table: {:?}", in_table.difference(&in_dll).collect::<Vec<_>>());
    assert!(missing.is_empty(), "{} table names are not in particles.dll: {:?}", missing.len(), &missing[..missing.len().min(40)]);
    assert_eq!(in_dll, in_table, "the DLL's C_OP_/C_INIT_ names differ from the table's: regenerate it");
}

#[test]
#[ignore = "reads the installed game"]
fn the_table_was_checked_on_the_installed_build() {
    let Some(corpus) = Corpus::open() else { return };
    let inf = std::fs::read_to_string(corpus.install().root().join("game/citadel/steam.inf")).unwrap_or_else(|e| panic!("steam.inf: {e}"));
    let build: u32 =
        inf.lines().find_map(|l| l.strip_prefix("ClientVersion=")).and_then(|v| v.trim().parse().ok()).unwrap_or_else(|| panic!("no ClientVersion"));
    let s = schema();
    println!("table from dump build {}, verified on game build {VERIFIED_GAME_BUILD}, installed {build}", s.build);
    assert!(s.build <= build, "the table is newer than the game");
    assert_eq!(
        build, VERIFIED_GAME_BUILD,
        "the game updated: run every drift and corpus test, regenerate the table from a newer dump if they fail, then move VERIFIED_GAME_BUILD on"
    );
}

/// `m_` names in `particles.dll` that are no field of the table: other classes' members and engine strings. A new one
/// may be a new particle field the table lacks.
const OTHER_MEMBER_NAMES: usize = 174;

#[test]
#[ignore = "reads the installed game"]
fn particles_dll_has_no_member_name_the_table_lacks() {
    let Some(dll) = binary("particles.dll") else { return };
    let s = schema();
    let fields: BTreeSet<&str> = s.classes.iter().flat_map(|c| c.fields.iter().map(|f| f.name)).collect();
    let member = |n: &&String| n.starts_with("m_") && n.len() > 2 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let others: Vec<String> = strings(&dll).iter().filter(member).filter(|n| !fields.contains(n.as_str())).cloned().collect();
    println!("{} member names in particles.dll are not table fields: {others:?}", others.len());
    assert_eq!(others.len(), OTHER_MEMBER_NAMES, "particles.dll's member names changed: a field may be new");
}

#[test]
#[ignore = "reads the installed game"]
fn tier0_names_no_format_newer_than_the_crate_converts() {
    let Some(dll) = binary("tier0.dll") else { return };
    // `vpcfN` then NUL, wherever it starts: the linker may merge a name into the tail of another string.
    let versions: BTreeSet<u32> = (0..dll.len().saturating_sub(4))
        .filter(|&i| dll[i..].starts_with(b"vpcf"))
        .filter_map(|i| {
            let digits: Vec<u8> = dll[i + 4..].iter().take_while(|b| b.is_ascii_digit()).copied().collect();
            (dll.get(i + 4 + digits.len()) == Some(&0)).then(|| std::str::from_utf8(&digits).ok()?.parse().ok()).flatten()
        })
        .collect();
    println!("tier0.dll names vpcf{:?}", versions.last());
    assert_eq!(versions, (1..=u32::from(LATEST)).collect(), "tier0.dll's particle formats changed: add the new GUID and converter");
    for n in 1..=LATEST {
        let guid = Format::Vpcf(n).guid().unwrap();
        assert!(dll.windows(16).any(|w| w == guid.0), "tier0.dll does not hold the vpcf{n} GUID");
    }
}

#[test]
#[ignore = "reads the installed game"]
fn particles_dll_asks_for_the_current_format() {
    let Some(dll) = binary("particles.dll") else { return };
    let held: Vec<u8> = (1..=LATEST).filter(|&n| dll.windows(16).any(|w| w == Format::Vpcf(n).guid().unwrap().0)).collect();
    assert_eq!(held, [LATEST], "particles.dll holds the GUIDs of {held:?}");
}
