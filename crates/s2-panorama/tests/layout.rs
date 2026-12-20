//! The layout tree of every game layout: decode, typed walk, no-op and real edits.
//!
//! cargo test -p s2-panorama --release --all-features --test layout -- --ignored --nocapture

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::panorama_files;
use s2_kv3::Value;
use s2_panorama::layout::{Layout, NodeType, Value as AttrValue};
use s2_panorama::{File, Kind};
use s2_resource::{FourCC, Resource};
use s2_testkit::{Corpus, Report};

// Objects with an eType anywhere in the block, by type.
fn count_raw(v: &Value, out: &mut BTreeMap<String, usize>) {
    if let Some(m) = v.as_object() {
        if let Some(t) = v.get("eType").and_then(Value::as_str) {
            *out.entry(t.to_owned()).or_default() += 1;
        }
        m.iter().for_each(|(_, c)| count_raw(c, out));
    } else if let Some(a) = v.as_array() {
        a.iter().for_each(|c| count_raw(c, out));
    }
}

fn leaves(l: &Layout) -> Vec<(String, Value)> {
    l.document().leaves().map(|(p, v)| (p.to_string(), v.to_value())).collect()
}

#[test]
#[ignore = "reads the installed game"]
fn every_layout_tree() {
    let Some(corpus) = Corpus::open() else { return };
    let mut decode = Report::default();
    let mut walk = Report::default();
    let mut edit = Report::default();
    let mut types: BTreeMap<String, usize> = BTreeMap::new();
    let mut panel_types: BTreeMap<String, usize> = BTreeMap::new();
    let mut attrs: BTreeMap<String, usize> = BTreeMap::new();
    let (mut tokens, mut distinct, mut max_depth, mut empty_bodies) = (0, BTreeSet::new(), 0, 0);
    let mut hideout = None;
    for g in panorama_files(&corpus).into_iter().filter(|g| g.kind == Kind::Layout) {
        let name = format!("{}:{}", g.archive, g.path);
        let f = File::parse(&g.bytes, g.kind).unwrap();
        empty_bodies += usize::from(f.data().body().is_empty());
        let block = f.block(FourCC::LACO).unwrap();
        let l = match f.layout() {
            Ok(l) => l,
            Err(e) => {
                decode.fail("decode", &name, &e.to_string());
                continue;
            }
        };
        // No-op: the block and the whole file come back.
        let mut same = f.clone();
        same.set_layout(&l).unwrap();
        if l.encode().unwrap() == block && same.to_bytes().unwrap() == g.bytes {
            decode.pass("no-op");
        } else {
            decode.fail("no-op", &name, "bytes differ");
        }
        // The typed walk reaches every node of the block.
        let mut raw = BTreeMap::new();
        count_raw(&l.document().to_value(), &mut raw);
        let nodes = l.nodes();
        let mut typed: BTreeMap<String, usize> = BTreeMap::new();
        for n in &nodes {
            *typed.entry(n.type_name().unwrap_or("?").to_owned()).or_default() += 1;
            if n.node_type().is_none() {
                walk.fail("types", &name, "an eType the engine does not name");
            }
            max_depth = max_depth.max(n.path().segs().iter().filter(|s| matches!(s, s2_kv3::Seg::Key(k) if k == "child" || k == "vecChildren")).count());
        }
        if raw == typed {
            walk.pass("walk");
        } else {
            walk.fail("walk", &name, "the walk misses nodes");
        }
        for (t, n) in typed {
            *types.entry(t).or_default() += n;
        }
        for p in l.panels() {
            *panel_types.entry(p.panel_type().unwrap_or("?").to_owned()).or_default() += 1;
            for a in p.attributes() {
                *attrs.entry(a.name.to_owned()).or_default() += 1;
            }
        }
        for (_, t) in l.tokens() {
            tokens += 1;
            distinct.insert(t.to_ascii_lowercase());
        }
        // A real edit: the first text value; only that leaf changes, and only LaCo in the file.
        let Some(at) =
            l.panels().iter().flat_map(|p| p.attributes()).find(|a| matches!(a.value, AttrValue::Text(t) if !t.is_empty())).map(|a| a.node.path().clone())
        else {
            edit.pass("no text value");
            continue;
        };
        let mut e = l.clone();
        e.set_text(&at, "Edited \u{e9}").unwrap();
        let mut ef = f.clone();
        ef.set_layout(&e).unwrap();
        let out = ef.to_bytes().unwrap();
        let back = File::parse(&out, Kind::Layout).unwrap().layout().unwrap();
        let (before, after) = (leaves(&l), leaves(&back));
        let diff: Vec<_> = before.iter().zip(&after).filter(|(a, b)| a != b).collect();
        let want = format!("{at}.child.name");
        let r = Resource::parse(&out).unwrap();
        let others = r.blocks().iter().enumerate().all(|(i, b)| b.kind == FourCC::LACO || r.block(i) == f.resource().block(i));
        if before.len() == after.len() && diff.len() == 1 && diff[0].1 .0 == want && diff[0].1 .1.as_str() == Some("Edited \u{e9}") && others {
            edit.pass("one leaf");
        } else {
            edit.fail("one leaf", &name, "the edit changed more");
        }
        if g.path == "panorama/layout/hideout/hideout_in_world_label.vxml_c" && g.archive == "citadel" {
            let label = l.panel_by_id("Play").and_then(|p| p.panels().into_iter().find(|c| c.panel_type() == Some("Label")));
            hideout = label.map(|p| (p.text("text").map(str::to_owned), p.classes().join(" ")));
        }
    }
    decode.print();
    walk.print();
    edit.print();
    println!("node types {types:?}");
    let mut pt: Vec<_> = panel_types.iter().collect();
    pt.sort_by(|a, b| b.1.cmp(a.1));
    let mut at: Vec<_> = attrs.iter().collect();
    at.sort_by(|a, b| b.1.cmp(a.1));
    println!("panel types {} (top {:?})", pt.len(), &pt[..pt.len().min(6)]);
    println!("attribute names {} (top {:?})", at.len(), &at[..at.len().min(6)]);
    println!("#tokens {tokens}, distinct {}; deepest node {max_depth} below the root; empty DATA bodies {empty_bodies}", distinct.len());
    println!("hideout #Play label: {hideout:?}");
    let known: BTreeSet<&str> = NodeType::ALL.iter().map(|t| t.name()).collect();
    assert!(types.keys().all(|t| known.contains(t.as_str())));
    decode.assert_all_pass();
    walk.assert_all_pass();
    edit.assert_all_pass();
}
