//! Every localization file of the installed game, read as the engine reads it, written back, edited.
//!
//! cargo test -p s2-loc --release --test corpus -- --ignored --nocapture

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use s2_loc::{language_of, Fate, Issue, LocFile, Options, Stop};
use s2_testkit::{Corpus, Report};

const EDIT: &str = "Edited \"é\"\nline";

#[derive(Default)]
struct Counts {
    files: usize,
    pairs: usize,
    tokens: usize,
    overwrote: usize,
    same: usize,
    conditions: usize,
    dropped: BTreeMap<String, usize>,
    suffixes: BTreeMap<String, usize>,
    stops: BTreeMap<String, usize>,
    issues: BTreeMap<String, usize>,
    failing: Vec<String>,
    encodings: BTreeMap<String, usize>,
    edits: usize,
    restored: usize,
    raw_restored: usize,
}

/// Every `.txt` file under `dir`, in path order.
fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).map(|e| e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")) {
            out.push(p);
        }
    }
}

fn suffix_kind(key: &str) -> String {
    match key.rsplit_once(':') {
        Some((_, s)) if !s.is_empty() => format!(":{s}"),
        _ => "none".into(),
    }
}

fn count(f: &LocFile, c: &mut Counts) {
    c.files += 1;
    *c.encodings.entry(format!("{:?}", f.encoding())).or_default() += 1;
    c.pairs += f.pairs().len();
    c.tokens += f.tokens().count();
    for p in f.pairs() {
        match p.fate() {
            Fate::Overwrote { .. } => c.overwrote += 1,
            Fate::Same => c.same += 1,
            Fate::Dropped(d) => *c.dropped.entry(format!("{d:?}")).or_default() += 1,
            _ => {}
        }
        if p.condition().is_some() {
            c.conditions += 1;
        }
        *c.suffixes.entry(suffix_kind(&p.key())).or_default() += 1;
    }
    let stop = match f.stop() {
        Stop::Closed { .. } => "closed",
        Stop::End => "end",
        Stop::Bare { .. } => "bare",
        Stop::Fatal { .. } => "fatal",
        _ => "other",
    };
    *c.stops.entry(stop.into()).or_default() += 1;
    for d in f.issues() {
        let name = match d.issue {
            Issue::Locfail(l) => format!("locfail {l:?}"),
            Issue::Fatal(x) => format!("fatal {x:?}"),
            other => format!("{other:?}"),
        };
        *c.issues.entry(name).or_default() += 1;
    }
}

fn check(path: &str, bytes: &[u8], c: &mut Counts, report: &mut Report) {
    let Some(lang) = language_of(path) else {
        report.fail("name", path, "no language in the name");
        return;
    };
    let f = match LocFile::parse(bytes, &Options::default().with_language(lang)) {
        Ok(f) => f,
        Err(e) => {
            report.fail("parse", path, &e.to_string());
            return;
        }
    };
    count(&f, c);
    if f.reports_failure() {
        c.failing.push(path.to_owned());
    }
    if f.as_bytes() != bytes {
        report.fail("round trip", path, "bytes differ");
        return;
    }
    if f.fatal().is_some() {
        report.fail("fatal", path, "the game would die on this file");
        return;
    }
    if matches!(f.stop(), Stop::Bare { .. }) {
        report.fail("stop", path, "reading stops before the end of the tokens");
        return;
    }
    // One edit: only the value's bytes change, and putting the text back restores the file.
    let Some((name, old)) = f.tokens().next().map(|t| (t.name.into_owned(), t.value.into_owned())) else {
        report.pass("files without tokens");
        return;
    };
    // Keep a gender header, or the edit adds a LOCFAIL and is refused.
    let edit = match old.find("|#") {
        Some(i) if old.starts_with("#|") => format!("{}{EDIT}", &old[..i + 2]),
        _ => EDIT.to_owned(),
    };
    let mut g = f.clone();
    if let Err(e) = g.set(&name, &edit) {
        report.fail("edit", path, &e.to_string());
        return;
    }
    c.edits += 1;
    let b = g.as_bytes();
    let head = bytes.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = bytes[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let old_raw = bytes.len() - head - tail;
    let winner = &f.pairs()[f.winner(&name).unwrap_or(0)];
    if g.get(&name).as_deref() != Some(edit.as_str()) || g.pairs().len() != f.pairs().len() || old_raw > winner.value_bytes().len() * 2 + 2 {
        report.fail("edit", path, "the edit changed more than the value");
        return;
    }
    let mut h = g.clone();
    if h.set(&name, &old).is_ok() && h.as_bytes() == bytes {
        c.restored += 1;
    }
    if g.restore(&f, &name).is_err() || g.as_bytes() != bytes {
        report.fail("restore", path, "the raw value did not go back byte for byte");
        return;
    }
    c.raw_restored += 1;
    report.pass("files");
}

#[test]
#[ignore = "reads the installed game"]
fn every_localization_file() {
    let Some(corpus) = Corpus::open() else { return };
    let root = corpus.install().citadel_dir().join("resource").join("localization");
    let mut paths = Vec::new();
    files(&root, &mut paths);
    let mut c = Counts::default();
    let mut report = Report::default();
    for path in &paths {
        let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let rel = path.strip_prefix(&root).unwrap_or(path).to_string_lossy().replace('\\', "/");
        check(&rel, &bytes, &mut c, &mut report);
    }
    report.print();
    println!(
        "files {} {:?}, pairs {}, tokens {}, duplicates overwrote {} same {}, conditions {}, dropped {:?}",
        c.files, c.encodings, c.pairs, c.tokens, c.overwrote, c.same, c.conditions, c.dropped
    );
    println!("suffixes {:?}", c.suffixes);
    println!("stops {:?}", c.stops);
    println!("issues {:?}", c.issues);
    println!("files reporting failure {}: {:?}", c.failing.len(), c.failing);
    println!("edits {}, set back byte for byte {}, restored raw {}", c.edits, c.restored, c.raw_restored);
    assert!(c.files > 0, "no localization file under {}", root.display());
    report.assert_all_pass();
}
