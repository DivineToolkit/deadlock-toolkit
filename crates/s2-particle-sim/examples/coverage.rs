//! How much of the installed game this crate plays.
//! cargo run -p s2-particle-sim --release --example coverage -- [--all] [name part ...]
//! Counts hero files, or every file with `--all`; a name part prints what each matching file lacks instead.

use std::collections::BTreeMap;
use std::error::Error;

use s2_particle::ParticleFile;
use s2_particle_sim::coverage::{coverage, FileCoverage, Shares, VALUE_KINDS};
use s2_particle_sim::{State, Tables, REGISTRY};
use s2_testkit::{Corpus, Filter};

fn main() -> Result<(), Box<dyn Error>> {
    let (flags, parts): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let everything = flags.iter().any(|f| f == "--all");
    let Some(corpus) = Corpus::open() else { return Err("the game is not installed".into()) };
    let mut files = Vec::new();
    let mut unread = Vec::new();
    let filter = Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None };
    corpus.for_each(&filter, |item| {
        match ParticleFile::read(item.bytes).map_err(|e| e.to_string()).and_then(|f| FileCoverage::read(item.path, &f).map_err(|e| e.to_string())) {
            Ok(f) => files.push(f),
            Err(e) => unread.push(format!("{}: {e}", item.path)),
        }
    });
    if !parts.is_empty() {
        files.iter().filter(|f| parts.iter().any(|p| f.name.contains(p.as_str()))).for_each(print_file);
        return Ok(());
    }

    let library = std::fs::read(corpus.install().root().join("game/bin/win64/particles.dll"))?;
    let tables = Tables::from_particles_dll(&library)?;
    println!("particles.dll {:016x}, random table {:?}, noise tables {:?}", fnv(&library), tables.random_source(), tables.noise_source());
    println!("{} classes: {}", REGISTRY.len(), REGISTRY.iter().map(|d| d.name).collect::<Vec<_>>().join(", "));
    println!("{} value kinds beyond literals: {}", VALUE_KINDS.len(), VALUE_KINDS.join(", "));
    let hero = |f: &FileCoverage| f.name.starts_with("particles/abilities/") || f.name.starts_with("particles/heroes/");
    let c = coverage(&files, |f| everything || hero(f));
    println!("\n{} of {} files read", files.len(), files.len() + unread.len());
    unread.iter().for_each(|u| println!("  {u}"));
    print_shares(if everything { "files" } else { "hero files" }, &c.files);
    print_shares("whole effects", &c.effects);
    top("missing classes, by files", &c.missing_classes);
    top("missing value kinds, by files", &c.missing_kinds);
    top("approximate, by functions", &approximate(files.iter().filter(|f| everything || hero(f))));
    Ok(())
}

fn print_shares(what: &str, s: &Shares) {
    println!("{what}: {}", s.by_class.all);
    for (name, share) in [("by class", s.by_class), ("with value kinds", s.with_kinds), ("without a remark", s.exact)] {
        println!("  {name:<18}{:>6} {:>6.2} %", share.covered, share.percent());
    }
}

fn top(what: &str, counts: &BTreeMap<String, usize>) {
    let mut sorted: Vec<_> = counts.iter().collect();
    sorted.sort_by_key(|(name, n)| (std::cmp::Reverse(**n), name.as_str()));
    println!("\n{what} ({})", sorted.len());
    sorted.iter().take(25).for_each(|(name, n)| println!("  {n:>6} {name}"));
}

fn approximate<'a>(files: impl Iterator<Item = &'a FileCoverage>) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for f in files.flat_map(|f| &f.functions).filter(|f| !f.disabled) {
        if let State::Approximate(reasons) = &f.state {
            for r in reasons {
                *out.entry(format!("{}: {r}", f.class)).or_default() += 1;
            }
        }
    }
    out
}

fn print_file(f: &FileCoverage) {
    println!("{} {}", f.name, if f.exact { "(complete)" } else { "" });
    for g in &f.functions {
        match &g.state {
            State::Implemented => println!("  {} {}", g.path, g.class),
            State::Approximate(r) => println!("  {} {}: {}", g.path, g.class, r.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")),
            State::Missing(r) => println!("  {} {}: missing, {r}", g.path, g.class),
            _ => {}
        }
    }
    f.children.iter().for_each(|c| println!("  child {c}"));
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01B3))
}
