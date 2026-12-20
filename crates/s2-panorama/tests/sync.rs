//! The image table and RERL kept in step: a no-op sync leaves every file as it is, and a reference edit on every
//! layout brings the table and RERL along.
//!
//! cargo test -p s2-panorama --release --all-features --test sync -- --ignored --nocapture

mod common;

use common::{image_info, panorama_files, Archives};
use s2_panorama::link::NamedPaths;
use s2_panorama::table::source_name;
use s2_panorama::{File, Kind};
use s2_resource::{FourCC, Resource};
use s2_testkit::{Corpus, Report};

fn textures(f: &File<'_>) -> Vec<String> {
    let mut t: Vec<String> = f.data().images().iter().filter(|i| i.path.ends_with(".vtex")).map(|i| i.path.clone()).collect();
    t.sort();
    t
}

fn rerl_names(f: &File<'_>) -> Vec<String> {
    f.rerl().unwrap_or_default().into_iter().map(|r| r.name).collect()
}

#[test]
#[ignore = "reads the installed game"]
fn tables_and_rerl_stay_in_step() {
    let Some(corpus) = Corpus::open() else { return };
    let archives = Archives::open(&corpus);
    let named = NamedPaths::game();
    let files = panorama_files(&corpus);
    let mut noop = Report::default();
    let mut edit = Report::default();
    // Targets: a texture and a vector image the hideout style names.
    let hideout = files.iter().find(|g| g.path == "panorama/styles/in_world_hideout_panel.vcss_c").expect("hideout style");
    let h = File::parse(&hideout.bytes, Kind::Style).unwrap();
    let pick = |ext: &str| h.data().images().iter().find(|i| i.path.ends_with(ext)).map(|i| i.path.clone()).unwrap();
    let targets = [pick(".vtex"), pick(".vsvg")];
    println!("targets {targets:?}");
    for g in files.iter().filter(|g| matches!(g.kind, Kind::Style | Kind::Layout)) {
        let group = g.kind.extension();
        let name = format!("{}:{}", g.archive, g.path);
        let f = File::parse(&g.bytes, g.kind).unwrap();
        // RERL is the table's textures, and a sync with nothing changed writes the same bytes.
        if rerl_names(&f) == textures(&f) {
            noop.pass(&format!("{group} rerl = table textures"));
        } else {
            noop.fail(&format!("{group} rerl = table textures"), &name, "differ");
        }
        let mut s = f.clone();
        let before = s.named_images().unwrap();
        let synced = s.sync_images(&before, |_| None).unwrap();
        s.sync_rerl().unwrap();
        if synced == s2_panorama::Synced::default() && s.to_bytes().unwrap() == g.bytes {
            noop.pass(&format!("{group} no-op sync"));
        } else {
            noop.fail(&format!("{group} no-op sync"), &name, "bytes differ");
        }
        if g.kind != Kind::Layout {
            continue;
        }
        let l = f.layout().unwrap();
        let Some(slot) = l.references().into_iter().find(|r| !r.passthrough && r.attribute.is_some() && s2_panorama::table::is_image(r.target)) else {
            continue;
        };
        let (old, at) = (slot.target.to_ascii_lowercase(), slot.path.clone());
        for target in &targets {
            let source = format!("file://{{images}}/{}", source_name(target).trim_start_matches("panorama/images/"));
            let mut e = f.clone();
            let s = match e.set_layout_reference(&at, &source, &named, |p| image_info(&archives, p)) {
                Ok(s) => s,
                Err(err) => {
                    edit.fail("edit", &name, &err.to_string());
                    continue;
                }
            };
            let out = e.to_bytes().unwrap();
            let back = File::parse(&out, Kind::Layout).unwrap();
            let refs = back.layout().unwrap().image_refs().into_iter().map(str::to_ascii_lowercase).collect::<Vec<_>>();
            let still_old = refs.contains(&old);
            // The table: the old image gone when no longer named, the target in with its size, the rest as it was.
            let mut want: Vec<_> = f.data().images().iter().filter(|i| still_old || i.path != old).cloned().collect();
            if !want.iter().any(|i| i.path == *target) {
                let info = image_info(&archives, target).unwrap();
                let at = want.iter().position(|i| source_name(&i.path) > source_name(target)).unwrap_or(want.len());
                want.insert(at, s2_panorama::ImageRef::new(target.clone(), info.width, info.height, Some(info.source_crc)).unwrap());
            }
            let r = Resource::parse(&out).unwrap();
            let others = r
                .blocks()
                .iter()
                .all(|b| matches!(b.kind, FourCC::DATA | FourCC::LACO | FourCC::RERL) || r.find(b.kind).map(|x| x.1) == f.resource().find(b.kind).map(|x| x.1));
            let ok = back.data().images() == want
                && rerl_names(&back) == textures(&back)
                && (back.resource().find(FourCC::RERL).is_some() == !textures(&back).is_empty())
                && refs.contains(target)
                && s.left_out.is_empty()
                && others
                && back.data().body() == f.data().body();
            let group = if target.ends_with(".vtex") { "edit to a texture" } else { "edit to a vector image" };
            if ok {
                edit.pass(group);
            } else {
                edit.fail(group, &name, "table, RERL or other blocks out of step");
            }
        }
    }
    noop.print();
    edit.print();
    noop.assert_all_pass();
    edit.assert_all_pass();
}
