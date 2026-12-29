//! Every game style checked in the scope the engine loads it in: each layout's `STYLES` includes loaded in order
//! (imports included), each declaration's value replaced with the defines of that stack and checked.
//!
//! cargo test -p s2-panorama --release --all-features --test scope -- --ignored --nocapture

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::panorama_files;
use s2_panorama::layout::NodeType;
use s2_panorama::style::{check_value, Check, Dropped, Loaded, Sheet};
use s2_panorama::{File, Kind};
use s2_testkit::Corpus;

// Property, value as written, value replaced, why.
type Bad = (String, String, String, &'static str);
// Declaration (style, index) -> what is wrong with it.
type Found = BTreeMap<(String, usize), Bad>;

fn walk(l: &Loaded, texts: &BTreeMap<String, String>, covered: &mut BTreeSet<String>, found: &mut Found) {
    covered.insert(l.path.clone());
    if let Some(s) = texts.get(&l.path).and_then(|t| Sheet::scan(t).ok()) {
        for (i, ((_, _, d), v)) in s.declarations().zip(&l.values).enumerate() {
            if let Check::Invalid(why) = check_value(s.get(&d.name), v) {
                found.insert((l.path.clone(), i), (s.get(&d.name).to_owned(), s.get(&d.value).to_owned(), v.clone(), why));
            }
        }
    }
    for i in &l.imports {
        walk(i, texts, covered, found);
    }
}

#[test]
#[ignore = "reads the installed game"]
fn styles_in_their_layouts_scope() {
    let Some(corpus) = Corpus::open() else { return };
    let files = panorama_files(&corpus);
    // First copy of a path wins, as the first search path does.
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut layouts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for g in &files {
        let path = g.path.trim_end_matches("_c").to_ascii_lowercase();
        let f = File::parse(&g.bytes, g.kind).unwrap();
        match g.kind {
            Kind::Style if !texts.contains_key(&path) => {
                texts.insert(path, f.data().text().unwrap().to_owned());
            }
            Kind::Layout if !layouts.contains_key(&path) => {
                let l = f.layout().unwrap();
                let styles = l
                    .references()
                    .into_iter()
                    .filter(|r| r.section == Some(NodeType::Styles) && !r.passthrough)
                    .map(|r| r.target.to_ascii_lowercase())
                    .collect();
                layouts.insert(path, styles);
            }
            _ => {}
        }
    }
    let source = |p: &str| texts.get(p).cloned();
    let (mut loads, mut failures) = (0, Vec::new());
    let mut covered = BTreeSet::new();
    // Per layout: what it drops; a declaration counts once per layout.
    let mut dropped: BTreeMap<(String, usize), (BTreeSet<String>, Bad)> = BTreeMap::new();
    let mut seen: BTreeMap<(String, usize), BTreeSet<String>> = BTreeMap::new();
    for (layout, styles) in &layouts {
        let mut stack: Vec<Loaded> = Vec::new();
        for path in styles {
            let Some(text) = source(path) else {
                failures.push(format!("{layout}: {path}: no such style"));
                continue;
            };
            let loaded = match Sheet::scan(&text).map_err(|e| e.to_string()).and_then(|s| s.load(path, &stack, &source).map_err(|e| e.to_string())) {
                Ok(l) => l,
                Err(e) => {
                    failures.push(format!("{layout}: {path}: {e}"));
                    continue;
                }
            };
            loads += 1;
            let mut found = Found::new();
            let mut here = BTreeSet::new();
            walk(&loaded, &texts, &mut here, &mut found);
            for p in &here {
                let n = texts.get(p).and_then(|t| Sheet::scan(t).ok()).map_or(0, |s| s.declarations().count());
                for i in 0..n {
                    seen.entry((p.clone(), i)).or_default().insert(layout.clone());
                }
            }
            covered.extend(here);
            for (k, v) in found {
                dropped.entry(k).or_insert_with(|| (BTreeSet::new(), v)).0.insert(layout.clone());
            }
            stack.push(loaded);
        }
    }
    let always: Vec<_> = dropped.iter().filter(|(k, (ls, _))| seen.get(*k).is_some_and(|s| s == ls)).collect();
    println!("layouts {}, styles {}, style loads {loads}, load failures {}", layouts.len(), texts.len(), failures.len());
    for f in &failures {
        println!("  load failure {f}");
    }
    println!("styles loaded by some layout {} of {}", covered.len(), texts.len());
    println!("declarations dropped in some layout {}, in every layout that loads them {}", dropped.len(), always.len());
    let mut by_class: BTreeMap<String, usize> = BTreeMap::new();
    for ((style, i), (ls, (p, raw, v, why))) in &dropped {
        *by_class.entry(format!("{p} ({why})")).or_default() += 1;
        let all = if seen.get(&(style.clone(), *i)).is_some_and(|s| s == ls) { "every" } else { "some" };
        println!("  {style} #{i}: {p}: {raw:?} -> {v:?} ({why}) in {all} of its layouts, {} e.g. {}", ls.len(), ls.iter().next().map_or("", String::as_str));
    }
    println!("by property: {by_class:?}");
    // Each name left is defined in no game style, or only in a style these layouts do not load: a layout's
    // defines come from its own STYLES includes alone (`sub_180154CB0` gives each layout file an empty set).
    let names: BTreeSet<&str> = dropped.values().flat_map(|(_, (_, _, v, _))| s2_panorama::style::words(v)).collect();
    let mut defined_in: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
    for n in &names {
        let at = texts.iter().filter(|(_, t)| Sheet::scan(t).is_ok_and(|s| s.defines().iter().any(|(k, _)| k == n))).map(|(p, _)| p).collect();
        defined_in.insert(n, at);
    }
    println!("unresolved names and the styles that define them: {defined_in:?}");
    // Styles no layout loads: own defines only.
    let mut orphans = (0, 0, 0);
    for (path, text) in &texts {
        if covered.contains(path) {
            continue;
        }
        orphans.0 += 1;
        let s = Sheet::scan(text).unwrap();
        for (d, why) in s.invalid_values(None).unwrap() {
            match why {
                Dropped::Outside(_) => orphans.1 += 1,
                why => {
                    orphans.2 += 1;
                    println!("  not loaded by a layout: {path}: {}: {:?} ({why:?})", s.get(&d.name), s.get(&d.value));
                }
            }
        }
    }
    println!("styles no layout loads {}: refused values that may use an outside define {}, invalid {}", orphans.0, orphans.1, orphans.2);
    assert!(failures.is_empty());
    assert_eq!((layouts.len(), loads, covered.len(), texts.len()), (474, 1145, 412, 474));
    assert_eq!((dropped.len(), always.len()), (14, 14));
    assert_eq!(by_class.keys().collect::<Vec<_>>(), ["background-color (not a colour)"]);
    let purchased = "panorama/styles/citadel_mods_purchased_panel.vcss".to_owned();
    for (n, at) in &defined_in {
        let nowhere = ["weaponModsColor", "armorModsColor", "techModsColor"].contains(n);
        assert!(if nowhere { at.is_empty() } else { at == &[&purchased] }, "{n}: {at:?}");
    }
    let layouts_left: BTreeSet<&String> = dropped.values().flat_map(|(ls, _)| ls).collect();
    assert!(layouts_left.iter().all(|l| !layouts[*l].contains(&purchased)));
    assert_eq!((orphans.0, orphans.2), (62, 0));
}
