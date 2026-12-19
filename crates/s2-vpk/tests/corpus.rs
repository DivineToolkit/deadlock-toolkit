//! Sections and trailers of the installed game's archives.
//!
//! cargo test -p s2-vpk --release --test corpus -- --ignored --nocapture

use std::path::PathBuf;

use s2_vpk::{HashKind, TrailerCheck, VpkArchive, EMBEDDED_ARCHIVE};

#[test]
#[ignore = "reads the installed game"]
fn pak01_sections_are_read() {
    let Some(corpus) = s2_testkit::Corpus::open() else { return };
    let v = VpkArchive::open(corpus.install().game_vpk()).unwrap();
    let s = v.sections();
    assert_eq!(s.chunk_hashes.len() * 28, s.header.chunk_hashes_size as usize);
    assert!(s.chunk_hashes.iter().all(|c| c.kind == HashKind::Blake3));
    // The engine sorts by (pack, offset) with the dir file (0x7FFF) first.
    let key = |c: &s2_vpk::ChunkHash| (if c.archive == EMBEDDED_ARCHIVE { 0 } else { u32::from(c.archive) + 1 }, c.offset);
    let sorted = s.chunk_hashes.windows(2).all(|w| key(&w[0]) < key(&w[1]));
    assert!(sorted, "chunk hashes are in the engine's (pack, offset) order");
    assert_eq!(s.header.signature_size, 20);
    assert_eq!(s.signature.as_ref().map(Vec::len), Some(1082));
    println!(
        "pak01: {} chunk hashes, {} signature bytes, trailer {:?}",
        s.chunk_hashes.len(),
        s.signature.as_ref().map_or(0, Vec::len),
        v.verify_trailer().unwrap()
    );
}

#[test]
#[ignore = "reads the installed game"]
fn every_trailer_verifies() {
    let Some(corpus) = s2_testkit::Corpus::open() else { return };
    let install = corpus.install();
    let mut paths: Vec<PathBuf> =
        std::fs::read_dir(install.addons_dir()).unwrap().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with("_dir.vpk")).collect();
    paths.push(install.game_vpk());
    let mut report = s2_testkit::Report::default();
    for path in &paths {
        let name = path.display().to_string();
        let v = match VpkArchive::open(path) {
            Ok(v) => v,
            Err(e) => {
                report.fail("open", &name, &format!("{e}"));
                continue;
            }
        };
        let check = v.verify_trailer();
        match &check {
            Ok(TrailerCheck::Absent) => report.pass("no trailer"),
            Ok(c) if c.all_ok() => report.pass("trailer"),
            Ok(c) => report.fail("trailer", &name, &format!("{c:?}")),
            Err(e) => report.fail("trailer", &name, &format!("{e}")),
        }
        println!("{name}: {:?}", check.ok());
    }
    report.print();
    report.assert_all_pass();
}
