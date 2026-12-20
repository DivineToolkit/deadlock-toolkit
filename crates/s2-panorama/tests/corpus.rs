//! Every Panorama file of the installed game's two archives.
//!
//! cargo test -p s2-panorama --release --all-features --test corpus -- --ignored --nocapture

use std::collections::BTreeMap;

use s2_panorama::{File, Kind};
use s2_resource::{FourCC, Resource};
use s2_testkit::{Corpus, Filter, Report};

struct Game {
    path: String,
    bytes: Vec<u8>,
    kind: Kind,
}

fn panorama_files(corpus: &Corpus) -> Vec<Game> {
    let filter = Filter { extensions: Kind::ALL.iter().map(|k| format!("{}_c", k.extension())).collect(), ..Filter::default() };
    let mut out = Vec::new();
    corpus.for_each(&filter, |item| {
        if let Some(kind) = Kind::from_path(item.path) {
            out.push(Game { path: item.path.to_owned(), bytes: item.bytes.to_vec(), kind });
        }
    });
    out
}

fn blocks(r: &Resource<'_>) -> String {
    r.blocks().iter().map(|b| b.kind.to_string()).collect::<Vec<_>>().join(" ")
}

#[test]
#[ignore = "reads the installed game"]
fn every_file_splits_and_rebuilds() {
    let Some(corpus) = Corpus::open() else { return };
    let files = panorama_files(&corpus);
    let mut same = Report::default();
    let mut edit = Report::default();
    let mut shapes: BTreeMap<String, usize> = BTreeMap::new();
    let (mut text, mut not_text, mut svg_crc, mut svg) = (0, Vec::new(), 0, 0);
    for g in &files {
        let group = g.kind.extension();
        let f = match File::parse(&g.bytes, g.kind) {
            Ok(f) => f,
            Err(e) => {
                same.fail(group, &g.path, &e.to_string());
                continue;
            }
        };
        *shapes.entry(format!("{group} v{} {}", f.resource().version(), blocks(f.resource()))).or_default() += 1;
        match f.to_bytes() {
            Ok(b) if b == g.bytes => same.pass(group),
            Ok(_) => same.fail(group, &g.path, "bytes differ"),
            Err(e) => same.fail(group, &g.path, &e.to_string()),
        }
        let d = f.data();
        if d.to_bytes() != f.resource().data().unwrap() {
            same.fail(&format!("{group}/data"), &g.path, "DATA differs");
        }
        if g.kind.is_text() {
            match d.text() {
                Ok(_) => text += 1,
                Err(_) => not_text.push(g.path.clone()),
            }
        }
        if g.kind == Kind::VectorImage {
            svg += 1;
            svg_crc += usize::from(d.stored_lead() == crc32fast::hash(d.body()));
        }
        // A body edit: only DATA changes, and the size field follows.
        let mut e = f.clone();
        let mut body = d.body().to_vec();
        body.extend_from_slice(b"/*x*/");
        e.data_mut().set_body(body.clone());
        let out = e.to_bytes().unwrap();
        let r = Resource::parse(&out).unwrap();
        let others_same = r.blocks().iter().enumerate().all(|(i, b)| b.kind == FourCC::DATA || r.block(i) == f.resource().block(i));
        let back = File::parse(&out, g.kind).unwrap();
        if others_same && back.data().body() == body && back.data().images() == d.images() && r.header().size as usize == out.len() {
            edit.pass(group);
        } else {
            edit.fail(group, &g.path, "edit changed more than DATA");
        }
    }
    same.print();
    edit.print();
    for (s, n) in &shapes {
        println!("{n:>6}  {s}");
    }
    println!("files {}, text bodies UTF-8 {text}, not {:?}, vsvg lead = crc32(body) {svg_crc} of {svg}", files.len(), not_text);
    same.assert_all_pass();
    edit.assert_all_pass();
    assert_eq!(svg_crc, svg);
}
