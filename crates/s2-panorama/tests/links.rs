//! Every file a style, layout or table names, resolved as the engine resolves it, against the game's files.
//!
//! cargo test -p s2-panorama --release --all-features --test links -- --ignored --nocapture

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::{panorama_files, Archives};
use s2_panorama::link::{game_file, resolve, style_urls, NamedPaths, Unresolved};
use s2_panorama::{File, Kind};
use s2_resource::{rerl, FourCC};
use s2_testkit::{Corpus, Report};

// `file://` and `s2r://` links inside a text value (event handlers).
fn text_links(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for scheme in ["file://", "s2r://"] {
        let mut from = 0;
        while let Some(i) = text[from..].find(scheme).map(|n| from + n) {
            let end = text[i..].find([')', ';', ',', '\'', '"', ' ']).map_or(text.len(), |n| i + n);
            out.push(&text[i..end]);
            from = end;
        }
    }
    out
}

struct Check<'a> {
    archives: &'a Archives,
    game: &'a Path,
    report: Report,
    missing: BTreeMap<String, Vec<String>>,
    not_files: BTreeMap<String, usize>,
}

impl Check<'_> {
    fn exists(&self, resource: &str) -> bool {
        let file = game_file(resource);
        self.archives.has(&file) || ["citadel", "core"].iter().any(|d| self.game.join(d).join(&file).is_file())
    }

    fn one(&mut self, group: &str, from: &str, text: &str, named: &NamedPaths) {
        match resolve(text, named) {
            Ok(path) => {
                let ext = path.rsplit('.').next().unwrap_or_default().to_owned();
                let group = format!("{group}/{ext}");
                if self.exists(&path) {
                    self.report.pass(&group);
                } else {
                    self.report.fail(&group, from, "names a file the game does not have");
                    self.missing.entry(group).or_default().push(path);
                }
            }
            Err(Unresolved::NotAFile(s)) => *self.not_files.entry(format!("{group} {s:?}")).or_default() += 1,
            Err(e) => self.report.fail(group, from, &format!("{text}: {e}")),
        }
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_reference_names_a_game_file() {
    let Some(corpus) = Corpus::open() else { return };
    let archives = Archives::open(&corpus);
    let config = archives.read("panorama/panorama_config.txt").expect("panorama_config.txt");
    let named = NamedPaths::parse(&config).expect("NamedPaths");
    assert_eq!(named, NamedPaths::game(), "the shipped NamedPaths changed");
    let game = corpus.install().root().join("game");
    let mut c = Check { archives: &archives, game: &game, report: Report::default(), missing: BTreeMap::new(), not_files: BTreeMap::new() };
    for g in panorama_files(&corpus) {
        let from = format!("{}:{}", g.archive, g.path);
        // The other manifests are sound manifests.
        if g.kind == Kind::Manifest && !g.path.starts_with("panorama/") {
            continue;
        }
        let Ok(f) = File::parse(&g.bytes, g.kind) else { continue };
        for i in f.data().images() {
            c.one("table", &from, &i.path, &named);
        }
        if let Some((_, b)) = f.resource().find(FourCC::RERL) {
            for r in rerl::read(b).unwrap() {
                c.one("rerl", &from, &r.name, &named);
            }
        }
        match g.kind {
            Kind::Style => {
                for u in style_urls(f.data().text().unwrap()) {
                    c.one("style url", &from, u.text, &named);
                }
            }
            Kind::Layout => {
                let l = f.layout().unwrap();
                for r in l.references() {
                    let group = match (r.section, r.passthrough) {
                        (_, true) => "layout passthrough",
                        (Some(s2_panorama::layout::NodeType::PanelAttribute), _) => "layout attribute",
                        _ => "layout include",
                    };
                    c.one(group, &from, r.target, &named);
                }
                for (_, t) in l.text_values() {
                    for link in text_links(t) {
                        c.one("layout text", &from, link, &named);
                    }
                }
            }
            _ => {}
        }
    }
    c.report.print();
    println!("not files: {:?}", c.not_files);
    for (group, paths) in &c.missing {
        let mut dirs: BTreeMap<&str, usize> = BTreeMap::new();
        for p in paths {
            *dirs.entry(p.rsplit_once('/').map_or("", |x| x.0)).or_default() += 1;
        }
        let mut distinct = paths.clone();
        distinct.sort();
        distinct.dedup();
        println!("{group}: {} missing ({} distinct) in {} folders", paths.len(), distinct.len(), dirs.len());
        let mut shown: Vec<&String> = paths.iter().filter(|p| !p.contains("/book_images/")).collect();
        shown.dedup();
        if !shown.is_empty() {
            println!("  not book images: {shown:?}");
        }
    }
    // Only unshipped book images may be missing.
    let others: usize = c.missing.values().flatten().filter(|p| !p.contains("/book_images/")).count();
    assert_eq!(others, 0, "references to missing files beyond the book images");
}
