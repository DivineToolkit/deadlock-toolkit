//! Every game style scanned: write-back, a census of properties and at-rules, every `url(...)` against the image
//! table and RERL, a one-value edit and a URL edit per file.
//!
//! cargo test -p s2-panorama --release --test style -- --ignored --nocapture

mod common;

use std::collections::BTreeMap;

use common::{image_info, panorama_files, Archives};
use s2_panorama::link::{scheme, style_urls, NamedPaths, Scheme};
use s2_panorama::style::{check_value, substitute, Check, ItemKind, Sheet};
use s2_panorama::table::{is_image, source_name};
use s2_panorama::{File, Kind};
use s2_testkit::{Corpus, Report};

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v.dedup();
    v
}

#[test]
#[ignore = "reads the installed game"]
fn every_style_scans() {
    let Some(corpus) = Corpus::open() else { return };
    let archives = Archives::open(&corpus);
    let named = NamedPaths::game();
    let mut scan = Report::default();
    let mut refs = Report::default();
    let mut edit = Report::default();
    let mut props: BTreeMap<String, usize> = BTreeMap::new();
    let mut items: BTreeMap<&str, usize> = BTreeMap::new();
    let mut url_kinds: BTreeMap<String, usize> = BTreeMap::new();
    let (mut decls, mut urls, mut frames) = (0, 0, 0);
    let mut exceptions = Vec::new();
    let (mut checked, mut unchecked, mut invalid) = (BTreeMap::<String, usize>::new(), 0, Vec::new());
    let styles: Vec<_> = panorama_files(&corpus).into_iter().filter(|g| g.kind == Kind::Style).collect();
    // Each style's text by resource path (first archive wins), for the defines of imported styles.
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    for g in &styles {
        let f = File::parse(&g.bytes, g.kind).unwrap();
        texts.entry(g.path.trim_end_matches("_c").to_owned()).or_insert_with(|| f.data().text().unwrap().to_owned());
    }
    let imported = |text: &str| -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut seen = Vec::new();
        let mut todo: Vec<String> = Vec::new();
        let push = |t: &str, todo: &mut Vec<String>| {
            if let Ok(s) = Sheet::scan(t) {
                for i in s.items().iter().filter(|i| i.kind == ItemKind::Import) {
                    for u in s.urls().iter().filter(|u| s.items()[u.item].span == i.span) {
                        todo.push(s.get(&u.span).trim_start_matches("s2r://").to_ascii_lowercase());
                    }
                }
            }
        };
        push(text, &mut todo);
        while let Some(p) = todo.pop() {
            if seen.contains(&p) {
                continue;
            }
            seen.push(p.clone());
            if let Some(t) = texts.get(&p) {
                push(t, &mut todo);
                if let Ok(s) = Sheet::scan(t) {
                    out.splice(0..0, s.defines().into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())));
                }
            }
        }
        out
    };
    // Defines of every style: a layout loads several styles and their defines meet.
    let mut global: BTreeMap<String, String> = BTreeMap::new();
    for t in texts.values() {
        if let Ok(s) = Sheet::scan(t) {
            for (k, v) in s.defines() {
                global.entry(k.to_owned()).or_insert_with(|| v.to_owned());
            }
        }
    }
    for g in styles.iter() {
        let name = format!("{}:{}", g.archive, g.path);
        let f = File::parse(&g.bytes, g.kind).unwrap();
        let text = f.data().text().unwrap();
        let s = match Sheet::scan(text) {
            Ok(s) => s,
            Err(e) => {
                scan.fail("scan", &name, &e.to_string());
                continue;
            }
        };
        if s.write() == text {
            scan.pass("scan and write");
        } else {
            scan.fail("scan and write", &name, "differs");
        }
        for i in s.items() {
            *items
                .entry(match i.kind {
                    ItemKind::Rule => "rule",
                    ItemKind::Define => "@define",
                    ItemKind::Import => "@import",
                    ItemKind::Keyframes => "@keyframes",
                    _ => "other",
                })
                .or_default() += 1;
            if i.kind == ItemKind::Keyframes {
                frames += i.blocks.len();
            }
        }
        let mut defines = imported(text);
        defines.extend(s.defines().into_iter().map(|(k, v)| (k.to_owned(), v.to_owned())));
        let lookup = |n: &str| defines.iter().rev().find(|(k, _)| k == n).map(|(_, v)| v.as_str()).or_else(|| global.get(n).map(String::as_str));
        for (_, _, d) in s.declarations() {
            decls += 1;
            let p = s.get(&d.name).to_ascii_lowercase();
            match check_value(&p, &substitute(s.get(&d.value), lookup)) {
                Check::Valid => *checked.entry(p.clone()).or_default() += 1,
                Check::Invalid(why) => invalid.push(format!("{name}: {p}: {:?} ({why})", s.get(&d.value))),
                _ => unchecked += 1,
            }
            *props.entry(p).or_default() += 1;
        }
        // The scanner's URLs are the plain finder's, in order.
        let found: Vec<&str> = s.urls().iter().map(|u| s.get(&u.span)).collect();
        let plain: Vec<&str> = style_urls(text).into_iter().map(|u| u.text).collect();
        if found == plain {
            refs.pass("urls = plain finder");
        } else {
            refs.fail("urls = plain finder", &name, "differ");
        }
        urls += found.len();
        for u in &found {
            let k = match scheme(u) {
                Some((Scheme::Resource, r)) => format!("s2r .{}", r.rsplit('.').next().unwrap_or_default()),
                Some((sc, _)) => format!("{sc:?}"),
                None => "no scheme".to_owned(),
            };
            *url_kinds.entry(k).or_default() += 1;
        }
        // Image URLs against the table, texture URLs against RERL.
        let images = sorted(
            found.iter().filter_map(|u| scheme(u).filter(|x| x.0 == Scheme::Resource)).map(|x| x.1.to_ascii_lowercase()).filter(|p| is_image(p)).collect(),
        );
        let table = sorted(f.data().images().iter().map(|i| i.path.clone()).collect());
        let textures: Vec<String> = images.iter().filter(|p| p.ends_with(".vtex")).cloned().collect();
        let rerl = sorted(f.rerl().unwrap().into_iter().map(|r| r.name).collect());
        if images == table && textures == rerl {
            refs.pass("image urls = table, texture urls = rerl");
        } else {
            let left: Vec<_> = images.iter().filter(|p| !table.contains(p)).collect();
            exceptions.push(format!("{name}: named but not in the table {left:?}"));
            refs.fail("image urls = table, texture urls = rerl", &name, "differ");
        }
        // One value edit (the first value with no URL): only that span changes.
        if let Some((_, _, d)) = s.declarations().find(|(_, _, d)| !s.get(&d.value).to_ascii_lowercase().contains("url(")) {
            let out = s.replace(&[(d.value.clone(), "0px")]).unwrap();
            let want = format!("{}0px{}", &text[..d.value.start], &text[d.value.end..]);
            let mut e = f.clone();
            e.edit_style(&[(d.value.clone(), "0px")], |_| None).unwrap();
            if out == want && e.data().text().unwrap() == want && e.data().images() == f.data().images() {
                edit.pass("one value");
            } else {
                edit.fail("one value", &name, "more changed");
            }
        }
        // A URL edit: the first image URL to another image, the table and RERL along.
        let Some(u) = s.urls().into_iter().find(|u| scheme(s.get(&u.span)).is_some_and(|x| x.0 == Scheme::Resource && is_image(x.1))) else {
            continue;
        };
        let old = scheme(s.get(&u.span)).map(|x| x.1.to_ascii_lowercase()).unwrap_or_default();
        let target = "panorama/images/masks/softedge_circle_sharp_png.vtex";
        let source = format!("file://{{images}}/{}", source_name(target).trim_start_matches("panorama/images/"));
        let mut e = f.clone();
        let synced = e.set_style_url(&u.span, &source, &named, |p| image_info(&archives, p)).unwrap();
        let after = e.named_images().unwrap();
        let in_table = |p: &str| e.data().image(p).is_some();
        let tex = sorted(e.data().images().iter().filter(|i| i.path.ends_with(".vtex")).map(|i| i.path.clone()).collect());
        let rerl = sorted(e.rerl().unwrap().into_iter().map(|r| r.name).collect());
        let old_ok = after.contains(&old) == in_table(&old) || !f.data().image(&old).is_some();
        if in_table(target) && old_ok && tex == rerl && synced.left_out.is_empty() && e.data().text().unwrap().contains(&format!("s2r://{target}")) {
            edit.pass("url to a texture");
        } else {
            edit.fail("url to a texture", &name, "table or RERL out of step");
        }
    }
    scan.print();
    refs.print();
    edit.print();
    for x in &exceptions {
        println!("{x}");
    }
    let mut top: Vec<_> = props.iter().collect();
    top.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    println!("items {items:?}, keyframe frames {frames}");
    println!("declarations {decls}, property names {}", props.len());
    println!("properties: {}", top.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", "));
    println!("urls {urls}: {url_kinds:?}");
    println!("values checked valid {} ({checked:?}), unchecked {unchecked}, invalid {}", checked.values().sum::<usize>(), invalid.len());
    for x in &invalid {
        println!("  invalid {x}");
    }
    scan.assert_all_pass();
    edit.assert_all_pass();
    assert_eq!(refs.failed(), 3, "only the three known table exceptions");
    // Six values name defines that no game style has; the engine drops those declarations.
    assert_eq!(invalid.len(), 6);
    assert!(invalid.iter().all(|x| x.starts_with("citadel:panorama/styles/ability_panel.vcss_c: background-color") && x.contains("ModsColor")));
}
