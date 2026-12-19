//! Timings on the installed game's pak01, best of three runs.
//!
//! cargo test -p s2-vpk --release --test timing -- --ignored --nocapture

use std::time::{Duration, Instant};

use s2_vpk::VpkArchive;

fn best<T>(mut f: impl FnMut() -> T) -> (Duration, T) {
    let t = Instant::now();
    let mut out = f();
    let mut best = t.elapsed();
    for _ in 0..2 {
        let t = Instant::now();
        out = f();
        best = best.min(t.elapsed());
    }
    (best, out)
}

fn row(name: &str, d: Duration, note: impl std::fmt::Display) {
    println!("| {name} | {:.2} ms | {note} |", d.as_secs_f64() * 1000.0);
}

#[test]
#[ignore = "reads the installed game"]
fn timing_on_pak01() {
    let Some(corpus) = s2_testkit::Corpus::open() else {
        eprintln!("no game install: skipped");
        return;
    };
    let pak = corpus.install().game_vpk();
    let (d, v) = best(|| VpkArchive::open(&pak).unwrap());
    println!("| Operation | Time | Result |\n|---|---|---|");
    row("open", d, format!("{} entries", v.entries().len()));
    let (d, n) = best(|| v.read_dir("").folders.len());
    row("read_dir(\"\")", d, format!("{n} folders"));
    let (d, n) = best(|| v.read_dir("particles/abilities").files.len());
    row("read_dir(\"particles/abilities\")", d, format!("{n} files"));
    let (d, n) = best(|| v.search("abrams").count());
    row("search(\"abrams\")", d, format!("{n} hits"));
    let paths: Vec<String> = v.entries().iter().map(|e| e.path().to_owned()).collect();
    let (d, n) = best(|| paths.iter().filter(|p| v.get(p).is_some()).count());
    row("get() every path", d, format!("{n} found"));
    let sample: Vec<_> = v.entries().iter().filter(|e| e.length() > 0).step_by(397).take(400).collect();
    let (d, n) = best(|| sample.iter().map(|&e| v.read_verified(e).unwrap().len()).sum::<usize>());
    row("read + CRC of 400 files", d, format!("{n} bytes"));
}
