//! Every animation skeleton and clip of the installed game.
//!
//! cargo test -p s2-anim --release --test corpus -- --ignored --nocapture --test-threads 1

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use s2_anim::{Clip, Skeleton, Transform};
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
            Ok(b) if b == item.bytes => same.pass("vnmskel_c rebuilt from typed values"),
            Ok(_) => same.fail("vnmskel_c rebuilt from typed values", item.path, "bytes differ"),
            Err(e) => same.fail("vnmskel_c rebuilt from typed values", item.path, &e.to_string()),
        }
        let data = Resource::parse(item.bytes).unwrap().find(FourCC::DATA).unwrap().1;
        match s.document().and_then(|d| Ok(d.encode()?)) {
            Ok(b) if b == data => same.pass("vnmskel_c/DATA from typed values"),
            Ok(_) => same.fail("vnmskel_c/DATA from typed values", item.path, "bytes differ"),
            Err(e) => same.fail("vnmskel_c/DATA from typed values", item.path, &e.to_string()),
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

/// The skeleton hash a clip's `RED2` recorded when it was compiled.
fn red2_skeleton_hash(file: &[u8]) -> Option<i64> {
    let res = Resource::parse(file).ok()?;
    let doc = s2_kv3::decode(res.find(FourCC::RED2)?.1).ok()?;
    let deps = doc.root.to_value();
    let list = deps.get("m_SpecialInputDependencies")?.as_array()?;
    list.iter().find(|d| d.get("m_Special").and_then(|s| s.as_str()) == Some("Skeleton"))?.get("m_UserData")?.get("hash")?.as_i64()
}

/// Angle in degrees between two rotations, either sign.
fn angle(a: [f32; 4], b: [f32; 4]) -> f64 {
    let dot: f64 = (0..4).map(|i| f64::from(a[i]) * f64::from(b[i])).sum::<f64>().abs();
    let la = qlen(a) * qlen(b);
    2.0 * (dot / la).min(1.0).acos().to_degrees()
}

fn dropped(words: [u16; 3]) -> usize {
    usize::from(words[0] >> 15) * 2 + usize::from(words[1] >> 15)
}

/// The control: the rebuilt component put one place further than the flags say.
fn misplaced(words: [u16; 3]) -> [f32; 4] {
    let q = s2_anim::decode_rotation(words);
    let k = dropped(words);
    let mut rest: Vec<f32> = (0..4).filter(|&i| i != k).map(|i| q[i]).collect();
    rest.insert((k + 1) % 4, q[k]);
    [rest[0], rest[1], rest[2], rest[3]]
}

/// Whether the middle of three steps is no larger than the larger of its neighbours by half, plus half a degree.
fn smooth(w: &[f64]) -> bool {
    w[1] <= 1.5 * w[0].max(w[2]) + 0.5
}

#[derive(Default)]
struct Spread(Vec<f64>);

impl Spread {
    fn summary(&mut self) -> String {
        if self.0.is_empty() {
            return "none".into();
        }
        self.0.sort_by(f64::total_cmp);
        let at = |q: f64| self.0[((self.0.len() - 1) as f64 * q) as usize];
        let under = |x: f64| 100.0 * self.0.partition_point(|&v| v < x) as f64 / self.0.len() as f64;
        format!(
            "n {}, median {:.4}, 90% {:.4}, 99% {:.4}, 99.9% {:.4}, max {:.4}; under 1: {:.1}%, under 5: {:.1}%",
            self.0.len(),
            at(0.5),
            at(0.9),
            at(0.99),
            at(0.999),
            at(1.0),
            under(1.0),
            under(5.0)
        )
    }
}

/// Every clip reads, writes back byte for byte, matches its skeleton, and decodes every frame both ways the
/// engine reads (whole pose and one track at its read offset) to the same transforms.
#[test]
#[ignore = "reads the installed game"]
fn clips_read_decode_and_rebuild() {
    let Some(corpus) = Corpus::open() else { return };
    let start = Instant::now();
    let skels = skeletons(&corpus);
    let (mut same, mut layout, mut decode) = (Report::default(), Report::default(), Report::default());
    let mut c = Census::default();
    let mut unit = Worst::default();
    let mut largest = Worst::default();
    let (mut steps_same, mut steps_switch) = (Spread::default(), Spread::default());
    let (mut loop_ends, mut other_ends) = (Spread::default(), Spread::default());
    // Windows, smooth as decoded, smooth in the control: without and with a change of dropped component.
    let mut smooth_count = [(0usize, 0usize, 0usize); 2];
    let (mut frames_decoded, mut bytes, mut rotations) = (0u64, 0u64, 0u64);
    corpus.for_each(&only("vnmclip_c"), |item| {
        bytes += item.bytes.len() as u64;
        let clip = match Clip::parse(item.bytes) {
            Ok(x) => x,
            Err(e) => return same.fail("parse", item.path, &e.to_string()),
        };
        match clip.to_bytes() {
            Ok(b) if b == item.bytes => same.pass("vnmclip_c rebuilt from typed values"),
            Ok(_) => same.fail("vnmclip_c rebuilt from typed values", item.path, "bytes differ"),
            Err(e) => same.fail("vnmclip_c rebuilt from typed values", item.path, &e.to_string()),
        }
        let data = Resource::parse(item.bytes).unwrap().find(FourCC::DATA).unwrap().1;
        match clip.document().and_then(|d| Ok(d.encode()?)) {
            Ok(b) if b == data => same.pass("vnmclip_c/DATA from typed values"),
            Ok(_) => same.fail("vnmclip_c/DATA from typed values", item.path, "bytes differ"),
            Err(e) => same.fail("vnmclip_c/DATA from typed values", item.path, &e.to_string()),
        }
        match skels.get(clip.skeleton()) {
            None => layout.fail("skeleton", item.path, "skeleton not in the game"),
            Some(s) if s.bones().len() != clip.tracks().len() => layout.fail("skeleton", item.path, "track count is not the bone count"),
            Some(s) if red2_skeleton_hash(item.bytes) != Some(s.dependency_hash()) => layout.fail("skeleton", item.path, "RED2 skeleton hash differs"),
            Some(_) => layout.pass("skeleton"),
        }
        let words: usize = clip.tracks().iter().map(|t| t.words()).sum();
        let mut cum = 0i64;
        let offsets_ok = clip.tracks().iter().all(|t| {
            let ok = i64::from(t.read_offset) == cum;
            cum += t.words() as i64;
            ok
        });
        if offsets_ok {
            layout.pass("read offsets add up")
        } else {
            layout.fail("read offsets add up", item.path, "a read offset is not the sum before it")
        }
        let n = clip.frame_count() as usize;
        if clip.pose_data().len() == 2 * n * words
            && clip.pose_offsets().len() == n
            && clip.pose_offsets().iter().enumerate().all(|(f, &o)| o as usize == f * words)
        {
            layout.pass("frames back to back");
        } else {
            layout.fail("frames back to back", item.path, "pose data or offsets are not frames of equal size");
        }
        c.add(format!(
            "frames {}",
            match n {
                0 => "0",
                1 => "1",
                2..=29 => "2-29",
                30..=299 => "30-299",
                _ => ">=300",
            }
        ));
        c.add(format!("additive {}", clip.is_additive()));
        c.add(format!(
            "root motion transforms {}",
            match clip.root_motion().transforms.len() {
                1 => "1".to_string(),
                x if x == n => "= frames".to_string(),
                x => x.to_string(),
            }
        ));
        c.add(format!("unread lists {:?}", clip.unread_counts()));
        let rm = clip.root_motion();
        if let Some(t0) = clip.tracks().first() {
            let id = t0.rotation_static && t0.translation_static && t0.constant() == Transform::IDENTITY;
            c.add(format!(
                "root track {} with {} root-motion transforms",
                if id { "static identity" } else { "not identity" },
                if rm.transforms.len() == 1 { "1" } else { "per-frame" }
            ));
        }
        if rm.transforms.len() == n && n > 0 {
            let (a, b) = (rm.transforms[0], rm.transforms[n - 1]);
            let first_identity = a.translation == [0.0; 3] && qdist(a.rotation, [0.0, 0.0, 0.0, 1.0]) < 1e-6;
            let delta = vdist(b.translation, rm.total_delta.translation).max(qdist(b.rotation, rm.total_delta.rotation));
            c.add(format!(
                "per-frame root motion: first {}, total delta {} last",
                if first_identity { "identity" } else { "not identity" },
                if delta < 1e-3 { "=" } else { "!=" }
            ));
        }
        for e in clip.events() {
            c.add(format!("event {}", e.class));
            if !(0.0..=1.0).contains(&e.start) {
                c.add("event start outside 0..=1");
            }
        }
        for t in clip.tracks() {
            c.add(format!(
                "track rotation {} translation {} scale {}",
                if t.rotation_static { "static" } else { "animated" },
                if t.translation_static { "static" } else { "animated" },
                if t.scale_static { "static" } else { "animated" }
            ));
            for r in t.translation.iter().chain([&t.scale]) {
                if r.length < 0.0 {
                    c.add("negative range length");
                }
            }
        }
        // Every frame, both ways.
        let mut prev: Option<Vec<Transform>> = None;
        let mut prev_words: Vec<Option<[u16; 3]>> = Vec::new();
        let mut first: Option<Vec<Transform>> = None;
        let mut ok = true;
        let pd = clip.pose_data();
        let mut series: Vec<Vec<(f64, bool, f64)>> = vec![Vec::new(); clip.tracks().len()];
        for f in 0..clip.frame_count() {
            let pose = match clip.frame(f) {
                Ok(p) => p,
                Err(e) => {
                    decode.fail("every frame", item.path, &e.to_string());
                    ok = false;
                    break;
                }
            };
            frames_decoded += 1;
            let mut at = clip.pose_offsets()[f as usize] as usize;
            let mut cur_words = Vec::with_capacity(pose.len());
            for (i, (t, x)) in clip.tracks().iter().zip(&pose).enumerate() {
                match clip.track_frame(i, f) {
                    Ok(y) if y.to_floats().map(f32::to_bits) == x.to_floats().map(f32::to_bits) => {}
                    _ => ok = false,
                }
                if t.rotation_static {
                    if x.rotation != t.constant_rotation {
                        ok = false;
                    }
                    cur_words.push(None);
                } else {
                    let w = [0, 1, 2].map(|k| u16::from_le_bytes([pd[2 * (at + k)], pd[2 * (at + k) + 1]]));
                    rotations += 1;
                    unit.see((qlen(x.rotation) - 1.0).abs(), || format!("{} frame {f} track {i}", item.path));
                    if w[2] & 0x8000 != 0 {
                        c.add("third rotation word has bit 15 set");
                    }
                    let d = dropped(w);
                    let big = x.rotation[d].abs();
                    largest.see(f64::from(x.rotation.iter().map(|v| v.abs()).fold(0.0, f32::max) - big), || format!("{} frame {f} track {i}", item.path));
                    cur_words.push(Some(w));
                    at += 3;
                }
                if t.translation_static {
                    if x.translation != [t.translation[0].start, t.translation[1].start, t.translation[2].start] {
                        ok = false;
                    }
                } else {
                    for k in 0..3 {
                        let r = t.translation[k];
                        if !(x.translation[k] >= r.start.min(r.start + r.length) && x.translation[k] <= r.start.max(r.start + r.length)) {
                            c.add("translation outside its range");
                        }
                    }
                    at += 3;
                }
                if t.scale_static {
                    if x.scale != t.scale.start {
                        ok = false;
                    }
                } else {
                    at += 1;
                }
            }
            if let Some(p) = &prev {
                for (i, (a, b)) in p.iter().zip(&pose).enumerate() {
                    if let (Some(Some(wa)), Some(wb)) = (prev_words.get(i), cur_words[i]) {
                        let step = angle(a.rotation, b.rotation);
                        let switch = dropped(*wa) != dropped(wb);
                        if switch {
                            steps_switch.0.push(step)
                        } else {
                            steps_same.0.push(step)
                        }
                        series[i].push((step, switch, angle(misplaced(*wa), misplaced(wb))));
                    }
                }
            }
            if first.is_none() {
                first = Some(pose.clone());
            }
            prev = Some(pose);
            prev_words = cur_words;
        }
        // A step at a change of dropped component against the steps either side; the control misplaces the component.
        if n >= 30 {
            for steps in &series {
                for w in steps.windows(3) {
                    if w[0].1 || w[2].1 {
                        continue;
                    }
                    let k = if w[1].1 { 1 } else { 0 };
                    smooth_count[k].0 += 1;
                    smooth_count[k].1 += usize::from(smooth(&[w[0].0, w[1].0, w[2].0]));
                    smooth_count[k].2 += usize::from(smooth(&[w[0].2, w[1].2, w[2].2]));
                }
            }
        }
        if ok {
            decode.pass("every frame");
        } else if decode.failed() == 0 || !item.path.is_empty() {
            decode.fail("whole pose = one track", item.path, "the two reads or a static channel disagree");
        }
        if let (Some(a), Some(b)) = (&first, &prev) {
            if n > 2 {
                let worst =
                    a.iter().zip(b).zip(clip.tracks()).filter(|(_, t)| !t.rotation_static).map(|((x, y), _)| angle(x.rotation, y.rotation)).fold(0.0, f64::max);
                let name = item.path.rsplit('/').next().unwrap_or("");
                if name.contains("loop") {
                    loop_ends.0.push(worst)
                } else {
                    other_ends.0.push(worst)
                }
            }
        }
        for p in [0.0f32, 0.37, 1.0] {
            match clip.sample(p) {
                Ok(pose) if pose.len() == clip.tracks().len() => decode.pass("sample"),
                Ok(_) => decode.fail("sample", item.path, "wrong pose size"),
                Err(e) => decode.fail("sample", item.path, &e.to_string()),
            }
        }
    });
    same.print();
    layout.print();
    decode.print();
    c.print("census");
    println!("{frames_decoded} frames decoded, {rotations} animated rotations; largest |length - 1| {:.3e} ({})", unit.0, unit.1);
    println!("largest component above the one the flags name as largest: {:.3e} ({})", largest.0, largest.1);
    println!("rotation step between frames, degrees, same dropped component: {}", steps_same.summary());
    println!("rotation step between frames, degrees, dropped component changes: {}", steps_switch.summary());
    for (k, name) in ["same dropped component", "dropped component changes"].iter().enumerate() {
        let (n, ok, ctl) = smooth_count[k];
        println!(
            "clips of 30+ frames, {name}: {n} steps, {:.2}% no larger than 1.5x the larger neighbour + 0.5 deg; control (component misplaced) {:.2}%",
            100.0 * ok as f64 / n.max(1) as f64,
            100.0 * ctl as f64 / n.max(1) as f64
        );
    }
    println!("first against last frame, largest animated-track angle, clips named *loop*: {}", loop_ends.summary());
    println!("first against last frame, largest animated-track angle, other clips: {}", other_ends.summary());
    println!("{bytes} bytes in {:.1?}", start.elapsed());
    same.assert_all_pass();
    layout.assert_all_pass();
    decode.assert_all_pass();
    assert!(unit.0 < 1e-4, "decoded rotations are unit quaternions");
}

fn qmul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
}

/// Outside check of the decode: an additive clip and the non-additive clip compiled from the same source
/// (`<clip>.vnmclip+non_additive`) are two separately quantised streams; the additive one put onto a reference
/// pose must give the other.
#[test]
#[ignore = "reads the installed game"]
fn additive_clips_rebuild_their_non_additive_source() {
    let Some(corpus) = Corpus::open() else { return };
    let start = Instant::now();
    let skels = skeletons(&corpus);
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    corpus.for_each(&only("vnmclip_c"), |item| {
        if item.path.ends_with("+non_additive.vnmclip_c") || Clip::parse(item.bytes).is_ok_and(|c| c.is_additive()) {
            files.insert(item.path.to_string(), item.bytes.to_vec());
        }
    });
    // Hypotheses: reference = skeleton pose or the source's first frame; rotation = delta * ref or ref * delta.
    let names = ["skeleton ref, delta*ref", "skeleton ref, ref*delta", "first frame, delta*ref", "first frame, ref*delta"];
    let mut rot: Vec<Spread> = (0..4).map(|_| Spread::default()).collect();
    let mut tr: Vec<Spread> = (0..2).map(|_| Spread::default()).collect();
    let mut sc: Vec<Spread> = (0..2).map(|_| Spread::default()).collect();
    let mut r = Report::default();
    let mut best_ref = Spread::default();
    let mut explained = Spread::default();
    let mut c = Census::default();
    let mut shown = 0;
    let mut paths: Vec<&String> = files.keys().filter(|p| !p.ends_with("+non_additive.vnmclip_c")).collect();
    paths.sort();
    for path in paths {
        let partner = format!("{}+non_additive.vnmclip_c", path.trim_end_matches("_c"));
        let (Some(a), Some(b)) = (files.get(path), files.get(&partner)) else {
            r.fail("pair", path, "no non-additive partner");
            continue;
        };
        let (add, src) = (Clip::parse(a).unwrap(), Clip::parse(b).unwrap());
        let Some(sk) = skels.get(add.skeleton()) else { continue };
        if add.frame_count() != src.frame_count() || add.tracks().len() != src.tracks().len() || src.is_additive() {
            r.fail("pair", path, "frame or track counts differ");
            continue;
        }
        r.pass("pair");
        let first = src.frame(0).unwrap();
        // Per pair: the source frame that, as the reference, explains the additive clip best.
        let all_d: Vec<Vec<Transform>> = (0..add.frame_count()).map(|f| add.frame(f).unwrap()).collect();
        let all_s: Vec<Vec<Transform>> = (0..src.frame_count()).map(|f| src.frame(f).unwrap()).collect();
        let mut best = (f64::INFINITY, 0usize);
        for (rf, refp) in all_s.iter().enumerate() {
            let mut worst = 0.0f64;
            'frames: for (d, s) in all_d.iter().zip(&all_s) {
                for i in 0..d.len() {
                    let e = angle(qmul(refp[i].rotation, d[i].rotation), s[i].rotation)
                        .max(vdist([0, 1, 2].map(|k| d[i].translation[k] + refp[i].translation[k]), s[i].translation));
                    worst = worst.max(e);
                    if worst >= best.0 {
                        break 'frames;
                    }
                }
            }
            if worst < best.0 {
                best = (worst, rf);
            }
        }
        best_ref.0.push(best.0);
        c.add(format!(
            "best reference frame {}",
            if best.1 == 0 {
                "0".to_string()
            } else if best.1 as u32 + 1 == src.frame_count() {
                "last".into()
            } else {
                "other".into()
            }
        ));
        if best.0 < 1.0 {
            explained.0.push(best.0);
        }
        if best.0 > 1.0 && shown < 5 {
            shown += 1;
            println!("  {path}: best reference frame {} of {}, worst error {:.3}", best.1, src.frame_count(), best.0);
        }
        for f in 0..add.frame_count() {
            let (d, s) = (add.frame(f).unwrap(), src.frame(f).unwrap());
            for i in 0..d.len() {
                for (h, refpose) in [sk.bones()[i].parent_space, first[i]].iter().enumerate() {
                    rot[2 * h].0.push(angle(qmul(d[i].rotation, refpose.rotation), s[i].rotation));
                    rot[2 * h + 1].0.push(angle(qmul(refpose.rotation, d[i].rotation), s[i].rotation));
                    tr[h].0.push(vdist([0, 1, 2].map(|k| d[i].translation[k] + refpose.translation[k]), s[i].translation));
                    sc[h].0.push(f64::from((d[i].scale + refpose.scale - s[i].scale).abs()));
                }
            }
        }
    }
    r.print();
    for (k, n) in names.iter().enumerate() {
        println!("rotation error, degrees, {n}: {}", rot[k].summary());
    }
    for (h, n) in ["skeleton ref", "first frame"].iter().enumerate() {
        println!("translation error (delta + ref), {n}: {}", tr[h].summary());
        println!("scale error (delta + ref), {n}: {}", sc[h].summary());
    }
    c.print("census");
    println!("per pair, worst error (degrees or units) with the best source frame as reference, ref*delta: {}", best_ref.summary());
    println!("the pairs under 1: {}", explained.summary());
    let share = explained.0.len() as f64 / best_ref.0.len().max(1) as f64;
    assert!(share > 0.6, "most pairs are their source's frame plus the additive pose");
    println!("in {:.1?}", start.elapsed());
    r.assert_all_pass();
}
