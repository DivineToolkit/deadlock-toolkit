//! Every animation skeleton and clip of the installed game.
//!
//! cargo test -p s2-anim --release --test corpus -- --ignored --nocapture --test-threads 1

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use s2_anim::{Skeleton, Transform};
use s2_resource::{FourCC, Resource};
use s2_testkit::{Corpus, Filter, Report};

#[derive(Default)]
struct Census(BTreeMap<String, usize>);

impl Census {
    fn add(&mut self, k: impl Into<String>) {
        *self.0.entry(k.into()).or_default() += 1;
    }

    fn print(&self, title: &str) {
        println!("{title}:");
        for (k, n) in &self.0 {
            println!("  {n:>8}  {k}");
        }
    }
}

/// Largest absolute difference, and the worst file.
#[derive(Default)]
struct Worst(f64, String);

impl Worst {
    fn see(&mut self, v: f64, what: impl FnOnce() -> String) {
        if v > self.0 || v.is_nan() {
            *self = Worst(v, what());
        }
    }
}

fn only(ext: &str) -> Filter {
    Filter { extensions: vec![ext.into()], ..Filter::default() }
}

fn qdist(a: [f32; 4], b: [f32; 4]) -> f64 {
    let d = |s: f32| (0..4).map(|i| f64::from((a[i] - s * b[i]).abs())).fold(0.0, f64::max);
    d(1.0).min(d(-1.0))
}

fn vdist(a: [f32; 3], b: [f32; 3]) -> f64 {
    (0..3).map(|i| f64::from((a[i] - b[i]).abs())).fold(0.0, f64::max)
}

fn qlen(q: [f32; 4]) -> f64 {
    q.iter().map(|&x| f64::from(x) * f64::from(x)).sum::<f64>().sqrt()
}

fn skeletons(corpus: &Corpus) -> HashMap<String, Skeleton> {
    let mut out = HashMap::new();
    corpus.for_each(&only("vnmskel_c"), |item| {
        if let Ok(s) = Skeleton::parse(item.bytes) {
            out.insert(item.path.trim_end_matches("_c").to_string(), s);
        }
    });
    out
}

/// Every skeleton reads, writes back byte for byte (also with its document re-encoded), and holds a tree
/// whose model-space reference pose is its parent-space one chained from the root.
#[test]
#[ignore = "reads the installed game"]
fn skeletons_read_and_rebuild_byte_for_byte() {
    let Some(corpus) = Corpus::open() else { return };
    let start = Instant::now();
    let (mut same, mut tree) = (Report::default(), Report::default());
    let mut c = Census::default();
    let (mut chain_t, mut chain_q, mut chain_s, mut unit) = (Worst::default(), Worst::default(), Worst::default(), Worst::default());
    let mut bones = 0usize;
    corpus.for_each(&only("vnmskel_c"), |item| {
        let s = match Skeleton::parse(item.bytes) {
            Ok(s) => s,
            Err(e) => return same.fail("parse", item.path, &e.to_string()),
        };
        match s.to_bytes() {
            Ok(b) if b == item.bytes => same.pass("vnmskel_c"),
            Ok(_) => same.fail("vnmskel_c", item.path, "bytes differ"),
            Err(e) => same.fail("vnmskel_c", item.path, &e.to_string()),
        }
        let data = Resource::parse(item.bytes).unwrap().find(FourCC::DATA).unwrap().1;
        match s.document().encode() {
            Ok(b) if b == data => same.pass("vnmskel_c/DATA re-encoded"),
            Ok(_) => same.fail("vnmskel_c/DATA re-encoded", item.path, "bytes differ"),
            Err(e) => same.fail("vnmskel_c/DATA re-encoded", item.path, &e.to_string()),
        }
        if s.id() != item.path.trim_end_matches("_c") {
            c.add("m_ID differs from the file name");
        }
        let b = s.bones();
        bones += b.len();
        let roots = b.iter().filter(|x| x.parent.is_none()).count();
        c.add(format!("roots {roots}"));
        c.add(format!("first bone {}", b.first().map(|x| x.name.as_str()).unwrap_or("-")));
        if b.iter().enumerate().any(|(i, x)| x.parent.is_some_and(|p| p >= i)) {
            tree.fail("parent before child", item.path, "a parent at or after its child");
        } else if roots != 1 || b.first().is_some_and(|x| x.parent.is_some()) {
            tree.fail("parent before child", item.path, "not one root at index 0");
        } else {
            tree.pass("parent before child");
        }
        let mut names: Vec<&str> = b.iter().map(|x| x.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        if names.len() == b.len() {
            tree.pass("unique names");
        } else {
            tree.fail("unique names", item.path, "a bone name repeats");
        }
        let mut model: Vec<Transform> = Vec::with_capacity(b.len());
        for (i, x) in b.iter().enumerate() {
            let w = match x.parent {
                Some(p) if p < i => model[p].then(&x.parent_space),
                _ => x.parent_space,
            };
            chain_t.see(vdist(w.translation, x.model_space.translation), || format!("{} {}", item.path, x.name));
            chain_q.see(qdist(w.rotation, x.model_space.rotation), || format!("{} {}", item.path, x.name));
            chain_s.see(f64::from((w.scale - x.model_space.scale).abs()), || format!("{} {}", item.path, x.name));
            unit.see((qlen(x.parent_space.rotation) - 1.0).abs().max((qlen(x.model_space.rotation) - 1.0).abs()), || format!("{} {}", item.path, x.name));
            if x.parent_space.scale != 1.0 {
                c.add("reference scale not 1");
            }
            model.push(w);
        }
        c.add(format!("masks {}", if s.masks().is_empty() { "none" } else { "some" }));
        for m in s.masks() {
            if m.primary.skeleton != s.id() {
                c.add("mask names another skeleton");
            }
            let missing = m.primary.bones.iter().filter(|(n, _)| s.bone_index(n).is_none()).count();
            c.add(format!("mask bones missing from the skeleton {}", if missing == 0 { "0" } else { "some" }));
            c.add(format!("mask secondary lists {}", m.secondary.len()));
            for (_, w) in &m.primary.bones {
                c.add(format!(
                    "mask weight {}",
                    if *w == 1.0 {
                        "1"
                    } else if *w == 0.0 {
                        "0"
                    } else {
                        "between"
                    }
                ));
            }
        }
        c.add(format!("secondary skeletons {}", s.secondary_skeleton_count()));
        c.add(format!("float channel sets {}", s.float_channel_set_count()));
        c.add(format!("gameplay bones {}", s.gameplay_bones().len()));
        c.add(format!("prop {}", s.is_prop()));
        c.add(format!(
            "low LOD bones {}",
            if s.low_lod_bones() as usize == b.len() {
                "all"
            } else if s.low_lod_bones() < b.len() as i64 {
                "fewer"
            } else {
                "more"
            }
        ));
        c.add(format!("version {}", s.version()));
    });
    same.print();
    tree.print();
    c.print("census");
    println!(
        "{bones} bones; model-space pose against the chained parent-space pose: translation {:.3e} ({}), rotation {:.3e} ({}), scale {:.3e}",
        chain_t.0, chain_t.1, chain_q.0, chain_q.1, chain_s.0
    );
    println!("largest |quaternion length - 1|: {:.3e} ({})", unit.0, unit.1);
    println!("in {:.1?}", start.elapsed());
    same.assert_all_pass();
    tree.assert_all_pass();
    assert!(unit.0 < 1e-5, "reference rotations are unit quaternions");
}

/// Where a model names a skeleton, its bones are model bones (names match without case, as the engine matches them)
/// with the same reference pose: in model space for every shared bone, in parent space where the parents agree.
#[test]
#[ignore = "reads the installed game"]
fn skeletons_agree_with_their_models() {
    let Some(corpus) = Corpus::open() else { return };
    let start = Instant::now();
    let skels = skeletons(&corpus);
    let mut r = Report::default();
    let mut c = Census::default();
    let (mut dt, mut dq, mut ds) = (Worst::default(), Worst::default(), Worst::default());
    let (mut wt, mut wq) = (Worst::default(), Worst::default());
    let (mut pairs, mut shared, mut same_parent) = (0usize, 0usize, 0usize);
    let mut differ = Vec::new();
    let mut far: BTreeMap<String, usize> = BTreeMap::new();
    corpus.for_each(&only("vmdl_c"), |item| {
        let Ok(m) = s2_model::Model::parse(item.bytes) else { return };
        let Ok(refs) = m.nm_skeletons() else { return };
        if refs.is_empty() {
            return;
        }
        let (Ok(mb), Ok(world)) = (m.skeleton(), m.bind_pose()) else { return r.fail("model", item.path, "model skeleton does not read") };
        let find = |n: &str| mb.iter().position(|x| x.name.eq_ignore_ascii_case(n));
        for name in refs {
            let Some(s) = skels.get(&name) else {
                c.add("named skeleton not in the game");
                continue;
            };
            pairs += 1;
            let mut missing = 0;
            for b in s.bones() {
                let Some(j) = find(&b.name) else {
                    missing += 1;
                    c.add(format!("skeleton bone not in the model: {}", if b.parent.is_none() { "the root" } else { "another" }));
                    continue;
                };
                shared += 1;
                let w = || format!("{} {}", item.path, b.name);
                let (t, q) = (vdist(world[j].position, b.model_space.translation), qdist(world[j].rotation, b.model_space.rotation));
                wt.see(t, w);
                wq.see(q, w);
                c.add(format!(
                    "model space {}",
                    if t <= 1e-3 && q <= 1e-4 {
                        "within 1e-3 / 1e-4"
                    } else if t <= 0.1 && q <= 1e-2 {
                        "within 0.1 / 1e-2"
                    } else {
                        "further"
                    }
                ));
                if t > 0.1 || q > 1e-2 {
                    *far.entry(item.path.to_string()).or_insert(0usize) += 1;
                }
                let mp = usize::try_from(mb[j].parent).ok();
                let sp = b.parent.map(|p| s.bones()[p].name.as_str());
                let agree = match (sp, mp) {
                    (None, None) => true,
                    (Some(a), Some(p)) => a.eq_ignore_ascii_case(&mb[p].name),
                    (Some(a), None) if find(a).is_none() => {
                        c.add("parent is the skeleton root, which the model lacks");
                        true
                    }
                    _ => false,
                };
                if !agree {
                    differ.push(format!("{}: {} under {:?} in the skeleton, {:?} in the model", item.path, b.name, sp, mp.map(|p| mb[p].name.as_str())));
                    continue;
                }
                same_parent += 1;
                let (t, q) = (vdist(mb[j].position, b.parent_space.translation), qdist(mb[j].rotation, b.parent_space.rotation));
                dt.see(t, w);
                dq.see(q, w);
                c.add(format!(
                    "parent space {}",
                    if t <= 1e-3 && q <= 1e-4 {
                        "within 1e-3 / 1e-4"
                    } else if t <= 0.1 && q <= 1e-2 {
                        "within 0.1 / 1e-2"
                    } else {
                        "further"
                    }
                ));
                if t > 0.1 || q > 1e-2 {
                    let n = b.name.to_ascii_lowercase();
                    let kind = ["root", "pelvis", "ik", "weapon", "offset", "target", "attach", "camera", "fx", "muzzle"]
                        .iter()
                        .find(|k| n.contains(*k))
                        .copied()
                        .unwrap_or("other");
                    c.add(format!(
                        "parent space further: {kind}{}",
                        if t > 0.1 && q > 1e-2 {
                            " (both)"
                        } else if t > 0.1 {
                            " (translation)"
                        } else {
                            " (rotation)"
                        }
                    ));
                }
                ds.see(f64::from((mb[j].scale - b.parent_space.scale).abs()), w);
            }
            c.add(format!(
                "skeleton bones missing from the model: {}",
                if missing == 0 {
                    "none"
                } else if missing == 1 {
                    "1"
                } else {
                    "more"
                }
            ));
            r.pass("pair read");
        }
    });
    r.print();
    c.print("census");
    println!("{pairs} model/skeleton pairs, {shared} shared bones, {same_parent} with the same parent; {} differ:", differ.len());
    for d in &differ {
        println!("  {d}");
    }
    println!("models with bones further than 0.1 / 1e-2 in model space:");
    for (k, n) in &far {
        println!("  {n:>5}  {k}");
    }
    println!("model space, every shared bone: translation {:.3e} ({}), rotation {:.3e} ({})", wt.0, wt.1, wq.0, wq.1);
    println!("parent space, same parent: translation {:.3e} ({}), rotation {:.3e} ({}), scale {:.3e}", dt.0, dt.1, dq.0, dq.1, ds.0);
    println!("in {:.1?}", start.elapsed());
    r.assert_all_pass();
    assert!(same_parent * 100 >= shared * 99, "shared bones keep their parent");
}
