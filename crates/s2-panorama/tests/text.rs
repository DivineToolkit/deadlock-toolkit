//! Every vector image and script: DATA rebuilt from the text alone, and a no-op text set gives the same file.
//!
//! cargo test -p s2-panorama --release --test text -- --ignored --nocapture

mod common;

use common::panorama_files;
use s2_panorama::{Data, File, Kind};
use s2_testkit::{Corpus, Report};

#[test]
#[ignore = "reads the installed game"]
fn svg_and_script_text_round_trip() {
    let Some(corpus) = Corpus::open() else { return };
    let mut r = Report::default();
    for g in panorama_files(&corpus).into_iter().filter(|g| matches!(g.kind, Kind::VectorImage | Kind::Script)) {
        let group = g.kind.extension();
        let f = File::parse(&g.bytes, g.kind).unwrap();
        let data = f.resource().data().unwrap();
        let mut e = f.clone();
        let ok = match g.kind {
            Kind::VectorImage => {
                let rebuilt = Data::vector_image(f.data().body(), f.resource().version()).to_bytes() == data;
                // The PNG one has no text; its bytes still come back.
                match f.svg() {
                    Ok(t) => {
                        let t = t.to_owned();
                        e.set_svg(&t).unwrap();
                        rebuilt
                    }
                    Err(_) => {
                        r.pass("vsvg not text (kept as bytes)");
                        rebuilt
                    }
                }
            }
            _ => {
                let t = f.script().unwrap().to_owned();
                e.set_script(&t).unwrap();
                f.data().to_bytes() == data
            }
        };
        if ok && e.to_bytes().unwrap() == g.bytes {
            r.pass(group);
        } else {
            r.fail(group, &g.path, "differs");
        }
    }
    r.print();
    r.assert_all_pass();
}
