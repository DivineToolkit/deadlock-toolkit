//! Every material of the installed game: read, write back, edit to itself, reorder, repoint.
//!
//! cargo test -p s2-material --release --test corpus -- --ignored --nocapture

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use s2_material::{name_order, Kind, Material, Value};
use s2_resource::rerl::ExtRef;
use s2_resource::FourCC;
use s2_testkit::{Corpus, Filter, Item, Report};

fn materials() -> Option<Vec<(String, Vec<u8>)>> {
    let corpus = Corpus::open()?;
    let filter = Filter { extensions: vec!["vmat_c".into()], every_nth: 1, max_per_extension: None };
    let mut all = Vec::new();
    corpus.for_each(&filter, |item: &Item<'_>| all.push((item.path.to_owned(), item.bytes.to_vec())));
    Some(all)
}

fn group(m: &Material<'_>) -> String {
    format!("vmat_c/{:?}", m.version())
}

/// The census of the format note: items per list over the corpus.
const CENSUS: [(Kind, usize); 11] = [
    (Kind::Int, 42_574),
    (Kind::Float, 42_992),
    (Kind::Vector, 44_202),
    (Kind::Texture, 25_330),
    (Kind::Dynamic, 1_407),
    (Kind::DynamicTexture, 129),
    (Kind::IntAttribute, 12_132),
    (Kind::FloatAttribute, 499),
    (Kind::VectorAttribute, 28),
    (Kind::TextureAttribute, 0),
    (Kind::StringAttribute, 1_523),
];

#[test]
#[ignore = "reads the installed game"]
fn every_material_reads_and_writes_back() {
    let Some(all) = materials() else { return };
    let start = Instant::now();
    let (mut read, mut same) = (Report::default(), Report::default());
    let mut counts: BTreeMap<Kind, usize> = BTreeMap::new();
    let mut shaders: BTreeSet<String> = BTreeSet::new();
    let mut named_as_path = 0;
    for (path, bytes) in &all {
        let m = match Material::parse(bytes) {
            Ok(m) => m,
            Err(e) => {
                read.fail("vmat_c", path, &e.to_string());
                continue;
            }
        };
        let g = group(&m);
        let landed = Kind::ALL.iter().all(|&k| m.params(k).count() == m.len(k) && m.has_list(k));
        if !landed {
            read.fail(&g, path, "an item is missing from the view or a list is missing");
            continue;
        }
        read.pass(&g);
        for k in Kind::ALL {
            *counts.entry(k).or_default() += m.len(k);
        }
        shaders.insert(m.shader().to_owned());
        named_as_path += usize::from(format!("{}_c", m.name()) == *path);
        match m.to_bytes() {
            Ok(out) if out == *bytes => same.pass(&g),
            Ok(_) => same.fail(&g, path, "bytes differ"),
            Err(e) => same.fail(&g, path, &e.to_string()),
        }
    }
    println!("{} materials in {:.1} s; {} shader names; m_materialName = path in {named_as_path}", all.len(), start.elapsed().as_secs_f64(), shaders.len());
    println!("items per list: {counts:?}");
    println!("\n## read (every item lands in the view)\n");
    read.print();
    println!("\n## to_bytes identical\n");
    same.print();
    read.assert_all_pass();
    same.assert_all_pass();
    for (k, n) in CENSUS {
        assert_eq!(counts[&k], n, "{k}");
    }
}

/// Every value of every list set to itself through the edit API; a changed value reads back.
#[test]
#[ignore = "reads the installed game"]
fn setting_every_value_to_itself_keeps_every_byte() {
    let Some(all) = materials() else { return };
    let (mut same, mut changed) = (Report::default(), Report::default());
    let mut set = 0usize;
    for (path, bytes) in &all {
        let Ok(m0) = Material::parse(bytes) else { continue };
        let g = group(&m0);
        let mut m = m0.clone();
        let mut failed = None;
        for kind in Kind::ALL {
            let items: Vec<(String, Value<'_>)> = m0.params(kind).map(|p| (p.name.to_owned(), p.value)).collect();
            for (name, value) in items {
                match m.set(kind, &name, value) {
                    Ok(_) => set += 1,
                    Err(e) => failed = Some(format!("{kind} {name}: {e}")),
                }
            }
        }
        // Also the name and the shader.
        let (name, shader) = (m0.name().to_owned(), m0.shader().to_owned());
        m.set_name(&name).unwrap();
        m.set_shader(&shader).unwrap();
        match (failed, m.to_bytes()) {
            (Some(e), _) => same.fail(&g, path, &e),
            (None, Ok(out)) if out == *bytes => same.pass(&g),
            (None, Ok(_)) => same.fail(&g, path, "bytes differ"),
            (None, Err(e)) => same.fail(&g, path, &e.to_string()),
        }
        // One float and one vector changed: read back, nothing else moves.
        let mut m = m0.clone();
        let float = m0.params(Kind::Float).next().map(|p| p.name.to_owned());
        let vector = m0.params(Kind::Vector).next().map(|p| p.name.to_owned());
        if let Some(f) = &float {
            m.set_float(f, 0.123).unwrap();
        }
        if let Some(v) = &vector {
            m.set_vector(v, [0.25, -2.0, 1.0, 0.0]).unwrap();
        }
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        let ok = float.as_ref().is_none_or(|f| back.get(Kind::Float, f) == Some(Value::Float(0.123)))
            && vector.as_ref().is_none_or(|v| back.get(Kind::Vector, v) == Some(Value::Vector([0.25, -2.0, 1.0, 0.0])))
            && Kind::ALL.iter().all(|&k| back.len(k) == m0.len(k))
            && Kind::ALL.iter().filter(|k| !matches!(k, Kind::Float | Kind::Vector)).all(|&k| back.params(k).eq(m0.params(k)));
        if ok {
            changed.pass(&g);
        } else {
            changed.fail(&g, path, "a changed value does not read back");
        }
    }
    println!("{set} values set to themselves\n\n## identical after setting every value to itself\n");
    same.print();
    println!("\n## a changed value reads back\n");
    changed.print();
    same.assert_all_pass();
    changed.assert_all_pass();
}

/// Every list sorted in the compiler's order; removing and re-inserting each item gives the same file.
#[test]
#[ignore = "reads the installed game"]
fn items_follow_the_compiler_order() {
    let Some(all) = materials() else { return };
    let start = Instant::now();
    let (mut sorted, mut reinsert) = (Report::default(), Report::default());
    let (mut items, mut duplicates, mut byte_order_differs, mut standalone_added) = (0usize, 0usize, 0usize, 0usize);
    for (path, bytes) in &all {
        let Ok(m0) = Material::parse(bytes) else { continue };
        let g = group(&m0);
        for kind in Kind::ALL {
            let names: Vec<&str> = m0.params(kind).map(|p| p.name).collect();
            let gk = format!("{g}/{kind}");
            if names.windows(2).all(|w| name_order(w[0], w[1]).is_le()) {
                sorted.pass(&gk);
            } else {
                sorted.fail(&gk, path, "not in order");
            }
            byte_order_differs += names.windows(2).filter(|w| w[0].cmp(w[1]) != name_order(w[0], w[1])).count();
            for (i, &name) in names.iter().enumerate() {
                if names.iter().filter(|n| n.eq_ignore_ascii_case(name)).count() > 1 {
                    duplicates += 1;
                    continue;
                }
                items += 1;
                let value = m0.params(kind).nth(i).map(|p| p.value);
                let Some(value) = value else { continue };
                let mut m = m0.clone();
                let r = m.remove(kind, name).and_then(|_| m.insert(kind, name, value)).and_then(|_| m.to_bytes());
                // A texture the child list does not name (a standalone .vtex resource) is added to it on insert.
                let standalone = match value {
                    Value::Texture(t) if !m0.child_resources().contains(&t) => Some(t),
                    _ => None,
                };
                match r {
                    Ok(out) if out == *bytes => reinsert.pass(&gk),
                    Ok(out) if standalone.is_some() => {
                        let back = Material::parse(&out).unwrap();
                        let mut kids = m0.child_resources();
                        kids.extend(standalone);
                        kids.sort();
                        let data = |m: &Material<'_>| m.resource().find(FourCC::DATA).map(|(_, b)| b.to_vec());
                        if back.child_resources() == kids && data(&back) == data(&m0) && back.references() == m0.references() {
                            reinsert.pass(&format!("{gk} (standalone texture, child list gains it)"));
                            standalone_added += 1;
                        } else {
                            reinsert.fail(&gk, path, &format!("{name}: bytes differ"));
                        }
                    }
                    Ok(_) => reinsert.fail(&gk, path, &format!("{name}: bytes differ")),
                    Err(e) => reinsert.fail(&gk, path, &format!("{name}: {e}")),
                }
            }
        }
    }
    println!(
        "{items} items removed and re-inserted in {:.1} s; {duplicates} items skipped (their name is listed twice); {byte_order_differs} neighbour pairs whose byte order differs; {standalone_added} standalone textures",
        start.elapsed().as_secs_f64()
    );
    println!("\n## sorted, ASCII case ignored\n");
    sorted.print();
    println!("\n## remove then insert: identical\n");
    reinsert.print();
    sorted.assert_all_pass();
    reinsert.assert_all_pass();
}

fn rerl_of(m: &Material<'_>) -> Vec<ExtRef> {
    m.references().map(<[ExtRef]>::to_vec).unwrap_or_default()
}

/// Repoints: to itself is identical; to another texture only that value, RERL and the child list change, and the
/// new RERL entry equals the entry of a game material that names the texture.
#[test]
#[ignore = "reads the installed game"]
fn texture_repoints_keep_the_references_in_step() {
    let Some(all) = materials() else { return };
    let (mut derived, mut self_same, mut other) = (Report::default(), Report::default(), Report::default());
    let mut children = BTreeMap::<String, usize>::new();
    // Every RERL entry the game has, by name.
    let mut entries: BTreeMap<String, ExtRef> = BTreeMap::new();
    let mut entry_conflicts = 0;
    let parsed: Vec<(&String, &Vec<u8>, Material<'_>)> = all.iter().filter_map(|(p, b)| Material::parse(b).ok().map(|m| (p, b, m))).collect();
    for (path, _, m) in &parsed {
        for r in rerl_of(m) {
            if let Some(prev) = entries.insert(r.name.clone(), r.clone()) {
                entry_conflicts += usize::from(prev != r);
            }
        }
        // RERL = the sorted set of texture params, with the game's ids.
        let want: Vec<ExtRef> = m.textures().map(|(_, t)| t.to_owned()).collect::<BTreeSet<_>>().iter().map(|t| ExtRef::named(t)).collect();
        let g = group(m);
        if rerl_of(m) == want && (m.references().is_some() == !want.is_empty()) {
            derived.pass(&g);
        } else {
            derived.fail(&g, path, "RERL is not the sorted texture set");
        }
        let mut multiset: Vec<&str> = m.textures().map(|(_, t)| t).collect();
        multiset.sort();
        let kids = m.child_resources();
        let key = if kids == multiset {
            "child list = sorted texture params, one per slot"
        } else if kids.len() + 1 == multiset.len() {
            "child list lacks one texture param"
        } else {
            "child list differs otherwise"
        };
        *children.entry(key.into()).or_default() += 1;
    }
    let textures: Vec<String> = entries.keys().cloned().collect();
    for (i, (path, bytes, m0)) in parsed.iter().enumerate() {
        let g = group(m0);
        let slots: Vec<(String, String)> = m0.textures().map(|(s, t)| (s.to_owned(), t.to_owned())).collect();
        let mut m = m0.clone();
        let r: Result<(), String> = slots.iter().try_for_each(|(s, t)| m.set_texture(s, t).map(|_| ()).map_err(|e| e.to_string()));
        match r.and_then(|_| m.to_bytes().map_err(|e| e.to_string())) {
            Ok(out) if out == **bytes => self_same.pass(&g),
            Ok(_) => self_same.fail(&g, path, "bytes differ"),
            Err(e) => self_same.fail(&g, path, &e),
        }
        let Some((slot, old)) = slots.first() else { continue };
        // A texture some other game material names and this one does not.
        let new = textures.iter().cycle().skip(i * 7 % textures.len().max(1)).take(textures.len()).find(|t| !slots.iter().any(|(_, x)| x == *t));
        let Some(new) = new else { continue };
        let mut m = m0.clone();
        m.set_texture(slot, new).unwrap();
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        let mut problems = Vec::new();
        // Blocks other than RERL, RED2 and DATA keep their bytes.
        let kinds = |m: &Material<'_>| m.resource().blocks().iter().map(|b| b.kind).collect::<Vec<_>>();
        if kinds(&back) != kinds(m0) {
            problems.push("block layout changed");
        }
        for (j, b) in m0.resource().blocks().iter().enumerate() {
            if ![FourCC::RERL, FourCC::RED2, FourCC::DATA].contains(&b.kind) && m0.resource().block(j) != back.resource().block(j) {
                problems.push("another block changed");
            }
        }
        // DATA: only that one value.
        let mut want = m0.data().root.to_value();
        if let Some(s2_kv3::Value::Object(root)) = Some(&mut want) {
            if let Some((_, s2_kv3::Value::Array(list))) = root.iter_mut().find(|(k, _)| k == "m_textureParams") {
                for item in list.iter_mut() {
                    if let s2_kv3::Value::Object(f) = item {
                        if f.iter().any(|(k, v)| k == "m_name" && v.as_str() == Some(slot)) {
                            for (k, v) in f.iter_mut() {
                                if k == "m_pValue" {
                                    *v = s2_kv3::Value::String(new.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        if back.data().root.to_value() != want {
            problems.push("DATA differs elsewhere");
        }
        // RERL: the sorted set, the new entry as the game writes it.
        let set: Vec<ExtRef> = back.textures().map(|(_, t)| t.to_owned()).collect::<BTreeSet<_>>().iter().map(|t| ExtRef::named(t)).collect();
        if rerl_of(&back) != set {
            problems.push("RERL is not the sorted texture set");
        }
        if rerl_of(&back).iter().find(|r| r.name == *new) != entries.get(new) {
            problems.push("the new RERL entry is not the game's");
        }
        // RED2: only the child list.
        let strip = |m: &Material<'_>| {
            let mut v = m.red2().map(|d| d.root.to_value());
            if let Some(s2_kv3::Value::Object(o)) = &mut v {
                o.retain(|(k, _)| k != "m_ChildResourceList");
            }
            v
        };
        if strip(&back) != strip(m0) {
            problems.push("RED2 differs beyond the child list");
        }
        let mut kids: Vec<String> = m0.child_resources().iter().map(|s| s.to_string()).collect();
        if let Some(at) = kids.iter().position(|k| k == old) {
            kids[at] = new.clone();
            kids.sort();
        }
        if back.child_resources() != kids {
            problems.push("child list not swapped");
        }
        if problems.is_empty() {
            other.pass(&g);
        } else {
            other.fail(&g, path, &problems.join(", "));
        }
    }
    println!("{} RERL entries named in the game; {entry_conflicts} names with two different entries", entries.len());
    println!("RED2 child lists: {children:?}");
    println!("\n## RERL derived from the texture params\n");
    derived.print();
    println!("\n## every texture repointed to itself: identical\n");
    self_same.print();
    println!("\n## one texture repointed to another game texture\n");
    other.print();
    derived.assert_all_pass();
    self_same.assert_all_pass();
    other.assert_all_pass();
    assert_eq!(entry_conflicts, 0);
}
