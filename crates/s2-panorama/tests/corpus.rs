//! Every Panorama file of the installed game's two archives.
//!
//! cargo test -p s2-panorama --release --all-features --test corpus -- --ignored --nocapture

mod common;

use std::collections::BTreeMap;

use common::panorama_files;

use s2_panorama::{File, Kind};
use s2_resource::{FourCC, Resource};
use s2_testkit::{Corpus, Report};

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
    let (mut style_lead, mut styles) = (0, 0);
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
        if g.kind == Kind::Style {
            let src = s2_panorama::File::parse(&g.bytes, g.kind).ok().and_then(|f| f.block(FourCC::RED2).map(common::input_crcs));
            let want = src.and_then(|c| c.get(&(g.path.trim_end_matches(".vcss_c").to_owned() + ".css")).copied());
            styles += 1;
            style_lead += usize::from(want.is_some() && want == d.source_crc());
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
    println!("vcss lead = crc32(body) ^ RED2 source .css CRC: {style_lead} of {styles}");
    assert_eq!(style_lead, styles);
}
