//! The format converters over every particle system of the installed game.
//!
//! cargo test -p s2-particle --release --test convert -- --ignored --nocapture

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};

use s2_kv3::{same_values, Node, Val, Value};
use s2_particle::{Format, List, ParticleFile, LATEST};
use s2_testkit::{Corpus, Filter};

const CLASSES: [&str; 6] = [
    "C_INIT_CreateWithinSphereTransform",
    "C_OP_RemapAverageScalarValuetoCP",
    "C_INIT_PositionPlaceOnGround",
    "C_INIT_CreateSpiralSphere",
    "C_OP_MaxVelocity",
    "C_OP_LightningSnapshotGenerator",
];

fn filter() -> Filter {
    Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None }
}

fn items(root: &Node, list: List) -> Vec<Value> {
    root.to_value().get(list.key()).and_then(Value::as_array).map(<[Value]>::to_vec).unwrap_or_default()
}

fn hash(v: &Value) -> u64 {
    let mut h = DefaultHasher::new();
    format!("{v:?}").hash(&mut h);
    h.finish()
}

fn vector(v: Option<&Value>) -> Option<[f32; 3]> {
    let a = v?.as_array()?;
    let f: Vec<f32> = a.iter().map(|x| x.as_f64().map(|d| d as f32)).collect::<Option<_>>()?;
    f.try_into().ok()
}

#[test]
#[ignore = "reads the installed game"]
fn every_older_file_converts_as_the_engine_does() {
    let Some(corpus) = Corpus::open() else { return };
    let mut per_format: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    let mut changed_classes: BTreeMap<String, usize> = BTreeMap::new();
    let mut changed_members: BTreeMap<String, usize> = BTreeMap::new();
    let mut failures: Vec<String> = Vec::new();
    let mut checked_y = [0usize; 2];
    let mut converted: Vec<(String, u8, u64)> = Vec::new();
    let mut newer: HashMap<u64, Vec<(String, u8)>> = HashMap::new();
    corpus.for_each(&filter(), |item| {
        let mut p = match ParticleFile::read(item.bytes) {
            Ok(p) => p,
            Err(e) => return failures.push(format!("{}: read: {e}", item.path)),
        };
        let from = p.format();
        let before = p.document().clone();
        let up = match p.upgrade() {
            Ok(u) => u,
            Err(e) => return failures.push(format!("{}: upgrade: {e}", item.path)),
        };
        let e = per_format.entry(from.to_string()).or_default();
        e[0] += 1;
        e[1] += up.objects;
        let after = p.document().clone();
        // (b) Converting again changes nothing.
        let mut again = p.clone();
        if again.upgrade().ok().map(|u| u.objects) != Some(0) || again.document() != &after {
            failures.push(format!("{}: a second upgrade changed the tree", item.path));
        }
        if from.is_current() {
            if after != before {
                failures.push(format!("{}: a current file changed", item.path));
            }
            newer.entry(hash(&after.root.to_value())).or_default().push((item.path.to_owned(), LATEST));
            return;
        }
        if let Format::Vpcf(n) = from {
            newer.entry(hash(&before.root.to_value())).or_default().push((item.path.to_owned(), n));
        }
        // The converted file writes and reads back as the same tree.
        match p.write().map(|b| ParticleFile::read(&b)) {
            Ok(Ok(back)) if back.document().root == after.root && back.format() == Format::CURRENT => {}
            _ => failures.push(format!("{}: the converted file does not read back", item.path)),
        }
        // Only the converter classes may differ, and nothing outside the function lists.
        let (Val::Object(b), Val::Object(a)) = (&before.root.value, &after.root.value) else { panic!("{}: no object", item.path) };
        for ((k, bv), (_, av)) in b.iter().zip(a) {
            if List::from_key(k).is_none() && !same_values(bv, av) {
                failures.push(format!("{}: root member {k} changed", item.path));
            }
        }
        let mut any = false;
        for list in List::ALL {
            for (bf, af) in items(&before.root, list).iter().zip(items(&after.root, list).iter()) {
                if bf == af {
                    continue;
                }
                any = true;
                let class = bf.get("_class").and_then(Value::as_str).unwrap_or("?").to_owned();
                if !CLASSES.contains(&class.as_str()) {
                    failures.push(format!("{}: {class} changed", item.path));
                }
                *changed_classes.entry(format!("{from} {class}")).or_default() += 1;
                let (bm, am) = (bf.as_object().unwrap(), af.as_object().unwrap());
                for (k, v) in am {
                    match bm.iter().find(|(bk, _)| bk == k) {
                        None => *changed_members.entry(format!("{class}.{k} added")).or_default() += 1,
                        Some((_, old)) if old != v => *changed_members.entry(format!("{class}.{k} changed")).or_default() += 1,
                        _ => {}
                    }
                }
                for (k, _) in bm.iter().filter(|(k, _)| !am.iter().any(|(ak, _)| ak == k)) {
                    *changed_members.entry(format!("{class}.{k} removed")).or_default() += 1;
                }
                // (c) The local speed rule, read independently: a literal or random table has Y negated, X and Z kept.
                if class == CLASSES[0] {
                    for key in ["m_LocalCoordinateSystemSpeedMin", "m_LocalCoordinateSystemSpeedMax"] {
                        let (Some(old), Some(new)) = (bf.get(key), af.get(key)) else { continue };
                        if old.as_object().is_none() {
                            // A bare vector is not converted.
                            if old != new {
                                failures.push(format!("{}: bare {key} changed", item.path));
                            }
                            continue;
                        }
                        let ty = old.get("m_nType").and_then(Value::as_str).unwrap_or("PVEC_TYPE_LITERAL");
                        let members: &[&str] = match ty {
                            "PVEC_TYPE_LITERAL" => &["m_vLiteralValue"],
                            "PVEC_TYPE_RANDOM_UNIFORM" => &["m_vRandomMin", "m_vRandomMax"],
                            _ => &[],
                        };
                        for m in members {
                            checked_y[0] += 1;
                            // An absent vector reads as zeros.
                            let o = if old.get(m).is_none() { Some([0.0; 3]) } else { vector(old.get(m)) };
                            let (Some(o), Some(n)) = (o, vector(new.get(m))) else {
                                failures.push(format!("{}: {key}.{m} not a vector: {:?} -> {:?}", item.path, old.get(m), new.get(m)));
                                continue;
                            };
                            if n == [o[0], -o[1], o[2]] {
                                checked_y[1] += 1;
                            } else {
                                failures.push(format!("{}: {key}.{m} {o:?} became {n:?}", item.path));
                            }
                        }
                    }
                }
            }
        }
        if any {
            if let Format::Vpcf(n) = from {
                converted.push((item.path.to_owned(), n, hash(&after.root.to_value())));
            }
        }
        if item.path.contains("wraith_muzzle_flash_casing") {
            for f in items(&after.root, List::Initializers).iter().filter(|f| f.get("_class").and_then(Value::as_str) == Some(CLASSES[0])) {
                println!("{} ({from}): min {:?}\n  max {:?}", item.path, f.get("m_LocalCoordinateSystemSpeedMin"), f.get("m_LocalCoordinateSystemSpeedMax"));
            }
        }
    });
    // (c) A file in an older format whose converted tree equals a newer file's tree as stored.
    let pairs: Vec<_> = converted
        .iter()
        .filter_map(|(path, n, h)| newer.get(h).map(|others| (path, n, others.iter().filter(|(_, m)| m > n).collect::<Vec<_>>())))
        .filter(|(_, _, o)| !o.is_empty())
        .collect();
    println!("files, objects acted on, per format: {per_format:?}");
    println!("changed functions: {changed_classes:?}");
    println!("changed members: {changed_members:?}");
    println!("local speed Y checked: {} of {}", checked_y[1], checked_y[0]);
    println!("{} converted files, {} with a newer twin: {pairs:?}", converted.len(), pairs.len());
    for f in failures.iter().take(30) {
        println!("FAIL {f}");
    }
    assert!(failures.is_empty(), "{} failures", failures.len());
}
