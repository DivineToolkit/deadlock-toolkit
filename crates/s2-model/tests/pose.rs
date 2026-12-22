//! The composed bind pose of every game model against the engine's arithmetic and the inverse bind poses its meshes store.
//!
//! The stored inverses do not tell the scale rules apart: game scales are 1 within 2.04e-4, and the inverses follow
//! no rule clearly better than the others. The comparison with `engine` below does, in the models with the largest scales.
//!
//! cargo test -p s2-model --release --test pose -- --ignored --nocapture

use std::collections::BTreeMap;

use s2_model::{Bone, BonePose, Model};
use s2_testkit::{Corpus, Filter, Report};

// a * b for row-major 3x4 matrices taken as 4x4 with a last row 0 0 0 1.
fn mul(a: &[f32; 12], b: &[f32; 12]) -> [f32; 12] {
    let mut m = [0.0; 12];
    for i in 0..3 {
        for j in 0..4 {
            let mut x = (0..3).map(|k| a[4 * i + k] * b[4 * k + j]).sum::<f32>();
            if j == 3 {
                x += a[4 * i + 3];
            }
            m[4 * i + j] = x;
        }
    }
    m
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

// Positions and scales as `meshsystem.dll` `sub_180030A70` chains them, in f64: parent + rotate(parent, local) * scale.
fn engine(bones: &[Bone]) -> Vec<([f64; 3], f64)> {
    let mut out: Vec<([f64; 3], [f64; 4], f64)> = Vec::new();
    for (i, b) in bones.iter().enumerate() {
        let (p, q, s) = usize::try_from(b.parent).ok().filter(|&p| p < i).map_or(([0.0; 3], [0.0, 0.0, 0.0, 1.0], 1.0), |p| out[p]);
        let (v, r) = (b.position.map(f64::from), b.rotation.map(f64::from));
        let u = [q[0], q[1], q[2]];
        let t = cross(u, v).map(|x| x + x);
        let w = cross(u, t);
        let at = std::array::from_fn(|k| p[k] + (v[k] + q[3] * t[k] + w[k]) * s);
        let c = cross(u, [r[0], r[1], r[2]]);
        let xyz: [f64; 3] = std::array::from_fn(|k| q[3] * r[k] + r[3] * u[k] + c[k]);
        let rot = [xyz[0], xyz[1], xyz[2], q[3] * r[3] - u[0] * r[0] - u[1] * r[1] - u[2] * r[2]];
        let len = rot.iter().map(|x| x * x).sum::<f64>().sqrt();
        out.push((at, rot.map(|x| x / len), s * f64::from(b.scale)));
    }
    out.into_iter().map(|(p, _, s)| (p, s)).collect()
}

// Farthest a pose's position lies from another's.
fn apart(a: [f32; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (f64::from(a[k]) - b[k]).powi(2)).sum::<f64>().sqrt()
}

/// How a child takes its parent's scale.
#[derive(Clone, Copy, Debug)]
enum Rule {
    /// The engine's: child offsets scaled by the parent's composed scale, scales multiplied down the chain.
    Inherit,
    /// Offsets not scaled by the parent; each bone keeps its own stored scale.
    OwnScale,
    /// Stored scales left out.
    NoScale,
    /// Offsets scaled by the parent's composed scale; the pose itself without scale.
    OffsetsOnly,
    /// Offsets scaled by the parent's own stored scale only; the pose without scale.
    ParentOwn,
}

const RULES: [Rule; 5] = [Rule::Inherit, Rule::OwnScale, Rule::NoScale, Rule::OffsetsOnly, Rule::ParentOwn];

fn compose(bones: &[Bone], rule: Rule) -> Vec<BonePose> {
    let mut out: Vec<BonePose> = Vec::with_capacity(bones.len());
    let mut scales: Vec<f32> = Vec::with_capacity(bones.len());
    for (i, b) in bones.iter().enumerate() {
        let pi = usize::try_from(b.parent).ok().filter(|&p| p < i);
        if matches!(rule, Rule::OffsetsOnly | Rule::ParentOwn) {
            let (parent, ps) = pi.map_or((BonePose::IDENTITY, 1.0), |p| (out[p], if matches!(rule, Rule::OffsetsOnly) { scales[p] } else { bones[p].scale }));
            let local = BonePose { position: b.position, rotation: b.rotation, scale: 1.0 };
            out.push(BonePose { scale: 1.0, ..BonePose { scale: ps, ..parent }.then(&local) });
            scales.push(ps * b.scale);
            continue;
        }
        scales.push(1.0);
        let local = BonePose { position: b.position, rotation: b.rotation, scale: if matches!(rule, Rule::NoScale) { 1.0 } else { b.scale } };
        let parent = usize::try_from(b.parent).ok().filter(|&p| p < i).map_or(BonePose::IDENTITY, |p| out[p]);
        let pose = match rule {
            Rule::Inherit | Rule::NoScale => BonePose { scale: if matches!(rule, Rule::NoScale) { 1.0 } else { parent.scale }, ..parent }.then(&local),
            Rule::OwnScale => BonePose { scale: local.scale, ..BonePose { scale: 1.0, ..parent }.then(&local) },
            Rule::OffsetsOnly | Rule::ParentOwn => unreachable!(),
        };
        out.push(pose);
    }
    out
}

// Largest rotation error and position error relative to the distance from the origin (at least 1) of pose * inverse.
fn error(pose: &BonePose, inv: &[f32; 12]) -> (f32, f32) {
    let id = mul(&pose.matrix(), inv);
    let size = pose.position.iter().fold(1f32, |a, x| a.max(x.abs()));
    let rot = (0..3).flat_map(|r| (0..3).map(move |c| (r, c))).map(|(r, c)| (id[4 * r + c] - f32::from(u8::from(r == c))).abs()).fold(0.0, f32::max);
    let pos = (0..3).map(|r| id[4 * r + 3].abs()).fold(0.0, f32::max);
    (rot, pos / size)
}

// f32 rounding down a chain, of the model's size: 5.4e-7 at most in the game.
const ROUNDING: f64 = 1e-6;

const BINS: [f32; 6] = [1e-5, 1e-4, 5e-4, 1e-3, 5e-3, 1e-2];

fn bin(x: f32) -> usize {
    BINS.iter().position(|&b| x < b).unwrap_or(BINS.len())
}

#[test]
#[ignore = "reads the installed game"]
fn bind_pose_times_stored_inverse_is_identity() {
    let Some(corpus) = Corpus::open() else { return };
    let mut gate = Report::default();
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    let (mut worst_rot, mut worst_pos) = (0f32, 0f32);
    let mut largest_scale = 0f32;
    let mut per_model = [[0u32; 7]; 5];
    let mut rule_worst = [(0f32, 0f32); 5];
    let mut sums = [0f64; 5];
    let (mut from_engine, mut scale_from_engine, mut unscaled) = (0f64, 0f64, (0f64, String::new()));
    let mut unit = 0f32;
    let mut composed = Report::default();
    let mut told_apart = 0;
    let filter = Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None };
    corpus.for_each(&filter, |item| {
        let m = Model::parse(item.bytes).unwrap();
        let bones = m.skeleton().unwrap();
        if bones.is_empty() {
            return;
        }
        let pose = match m.bind_pose() {
            Ok(p) => p,
            Err(e) => return gate.fail("vmdl_c", item.path, &e.to_string()),
        };
        *n.entry("models with bones".into()).or_default() += 1;
        let ordered = bones.iter().enumerate().all(|(i, b)| b.parent < 0 || (b.parent as usize) < i);
        *n.entry(format!("parents before children: {ordered}")).or_default() += 1;
        let off = bones.iter().map(|b| (b.scale - 1.0).abs()).fold(0f32, f32::max);
        largest_scale = largest_scale.max(off);
        if off > 0.0 {
            *n.entry("models with a bone scale other than 1".into()).or_default() += 1;
        }
        *n.entry("bones with a scale other than 1".into()).or_default() += bones.iter().filter(|b| b.scale != 1.0).count();
        let exact = engine(&bones);
        // Rounding grows with the farthest bone a chain passes through, not with where it ends.
        let size = exact.iter().flat_map(|(p, _)| p).fold(1f64, |a, x| a.max(x.abs()));
        let mut worst_here = 0f64;
        let mut plain_here = 0f64;
        for (i, (p, s)) in exact.iter().enumerate() {
            let (d, ds) = (apart(pose[i].position, *p) / size, (f64::from(pose[i].scale) - s).abs());
            worst_here = worst_here.max(d).max(ds);
            from_engine = from_engine.max(d);
            scale_from_engine = scale_from_engine.max(ds);
        }
        if worst_here < ROUNDING {
            composed.pass("vmdl_c");
        } else {
            composed.fail("vmdl_c", item.path, &format!("off the engine's pose by {worst_here:e}"));
        }
        for (b, (plain, (p, _))) in bones.iter().zip(compose(&bones, Rule::NoScale).iter().zip(&exact)) {
            let d = apart(plain.position, *p);
            plain_here = plain_here.max(d / size);
            if d > unscaled.0 {
                unscaled = (d, format!("{} {}", item.path, b.name));
            }
            unit = unit.max((b.rotation.iter().map(|x| x * x).sum::<f32>().sqrt() - 1.0).abs());
        }
        told_apart += usize::from(plain_here >= ROUNDING);
        let variants: Vec<Vec<BonePose>> = RULES.iter().map(|&r| compose(&bones, r)).collect();
        let mut model_worst = [(0f32, 0f32); 5];
        for mesh in m.meshes() {
            for mb in mesh.skeleton().unwrap().bones {
                let Some(i) = bones.iter().position(|b| b.name == mb.name) else { continue };
                for (k, v) in variants.iter().enumerate() {
                    let (r, p) = error(&v[i], &mb.inv_bind_pose);
                    model_worst[k] = (model_worst[k].0.max(r), model_worst[k].1.max(p));
                    sums[k] += f64::from(p);
                }
            }
        }
        for (k, w) in model_worst.iter().enumerate() {
            per_model[k][bin(w.1)] += 1;
            rule_worst[k] = (rule_worst[k].0.max(w.0), rule_worst[k].1.max(w.1));
        }
        *n.entry(format!("bone scales all 1: {}", bones.iter().all(|b| b.scale == 1.0))).or_default() += 1;
        *n.entry("bones with a scale off 1 by more than 1e-3".into()).or_default() += bones.iter().filter(|b| (b.scale - 1.0).abs() > 1e-3).count();
        let mut bad = None;
        for mesh in m.meshes() {
            for mb in mesh.skeleton().unwrap().bones {
                let Some(i) = bones.iter().position(|b| b.name == mb.name) else {
                    *n.entry("mesh bones not in the model skeleton".into()).or_default() += 1;
                    continue;
                };
                *n.entry("mesh bones compared".into()).or_default() += 1;
                let id = mul(&pose[i].matrix(), &mb.inv_bind_pose);
                let size = pose[i].position.iter().fold(1f32, |a, x| a.max(x.abs()));
                let rot =
                    (0..3).flat_map(|r| (0..3).map(move |c| (r, c))).map(|(r, c)| (id[4 * r + c] - f32::from(u8::from(r == c))).abs()).fold(0.0, f32::max);
                // What the engine's rule needs on the game's data: 5.47e-4 in rotation, 4.81e-3 of the distance in position.
                let pos = (0..3).map(|r| id[4 * r + 3].abs()).fold(0.0, f32::max);
                worst_rot = worst_rot.max(rot);
                worst_pos = worst_pos.max(pos / size);
                if rot > 5.5e-4 || pos > 4.9e-3 * size {
                    bad = Some(format!("{}: rotation off by {rot}, position by {pos} at {size}", mb.name));
                }
            }
        }
        match bad {
            None => gate.pass("vmdl_c"),
            Some(why) => gate.fail("vmdl_c", item.path, &why),
        }
    });
    for (k, v) in &n {
        println!("{v:>8}  {k}");
    }
    println!("largest |scale - 1| of a bone: {largest_scale:e}");
    println!("\nper model, the largest position error relative to the distance from the origin, by rule:");
    println!(
        "{:>10} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9}   largest rotation, position",
        "", "<1e-5", "<1e-4", "<5e-4", "<1e-3", "<5e-3", "<1e-2", ">=1e-2"
    );
    for (k, r) in RULES.iter().enumerate() {
        let h = per_model[k];
        println!(
            "{:>12} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9}   {:e}, {:e}",
            format!("{r:?}"),
            h[0],
            h[1],
            h[2],
            h[3],
            h[4],
            h[5],
            h[6],
            rule_worst[k].0,
            rule_worst[k].1
        );
    }
    println!("mean relative position error per mesh bone by rule: {:?}", sums.map(|x| x / n.get("mesh bones compared").map_or(1.0, |&c| c as f64)));
    println!("largest error: rotation {worst_rot:e}, position {worst_pos:e} of the distance from the origin (at least 1)");
    println!("largest difference from the engine's arithmetic in f64: position {from_engine:e} of the model's size, scale {scale_from_engine:e}");
    println!("largest move from leaving the scale out: {} units, {}", unscaled.0, unscaled.1);
    println!("models where leaving the scale out misses the engine's pose: {told_apart}");
    println!("largest | |q| - 1 | of a stored rotation: {unit:e}");
    println!("\n## composed bind pose equals the engine's arithmetic\n");
    composed.print();
    println!("\n## composed bind pose times the stored inverse is identity\n");
    gate.print();
    composed.assert_all_pass();
    assert!(told_apart > 0, "no game model tells the rules apart");
    gate.assert_all_pass();
}

fn floats8(n: s2_kv3::NodeRef<'_>) -> Option<[f32; 8]> {
    let v: Vec<f32> = n.items().map(|x| x.as_f64().map(|f| f as f32)).collect::<Option<_>>()?;
    v.try_into().ok()
}

/// The compiled animation skeletons store both reference poses: which rule turns the parent-space one into the model-space one.
#[test]
#[ignore = "reads the installed game"]
fn animation_skeletons_compose_their_reference_pose() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vnmskel_c".into()], every_nth: 1, max_per_extension: None };
    let mut per = [[0u32; 7]; 5];
    let mut worst = [(0f32, 0f32); 5];
    let (mut files, mut scaled, mut bones_n, mut largest) = (0, 0, 0usize, 0f32);
    let mut by_name: std::collections::HashMap<String, Vec<(String, [f32; 8])>> = std::collections::HashMap::new();
    corpus.for_each(&filter, |item| {
        let res = s2_resource::Resource::parse(item.bytes).unwrap();
        let (_, data) = res.find(s2_resource::FourCC::DATA).unwrap();
        let doc = s2_kv3::decode(data).unwrap();
        let get = |k: &str| doc.get(&k.parse().unwrap()).unwrap();
        let parents: Vec<i64> = get("m_parentIndices").items().map(|x| x.as_i64().unwrap()).collect();
        let local: Vec<[f32; 8]> = get("m_parentSpaceReferencePose").items().map(|x| floats8(x).unwrap()).collect();
        let model: Vec<[f32; 8]> = get("m_modelSpaceReferencePose").items().map(|x| floats8(x).unwrap()).collect();
        files += 1;
        bones_n += local.len();
        let names: Vec<String> = get("m_boneIDs").items().map(|x| x.as_str().unwrap().to_owned()).collect();
        by_name.insert(item.path.trim_end_matches("_c").to_owned(), names.into_iter().zip(local.iter().copied()).collect());
        let off = local.iter().map(|t| (t[3] - 1.0).abs()).fold(0f32, f32::max);
        largest = largest.max(off);
        scaled += usize::from(off > 0.0);
        let bones: Vec<Bone> = local
            .iter()
            .zip(&parents)
            .map(|(t, &p)| Bone {
                name: String::new(),
                parent: p as i32,
                position: [t[0], t[1], t[2]],
                rotation: [t[4], t[5], t[6], t[7]],
                scale: t[3],
                sphere: 0.0,
                flags: 0,
            })
            .collect();
        for (k, &r) in RULES.iter().enumerate() {
            let c = compose(&bones, r);
            let mut w = (0f32, 0f32);
            for (p, m) in c.iter().zip(&model) {
                let size = m[..3].iter().fold(1f32, |a, x| a.max(x.abs()));
                let d = (0..3).map(|i| (p.position[i] - m[i]).abs()).fold(0f32, f32::max) / size;
                let q = [m[4], m[5], m[6], m[7]];
                let dq = 1.0 - p.rotation.iter().zip(&q).map(|(a, b)| a * b).sum::<f32>().abs();
                w = (w.0.max(dq), w.1.max(d));
            }
            per[k][bin(w.1)] += 1;
            worst[k] = (worst[k].0.max(w.0), worst[k].1.max(w.1));
        }
    });
    println!("{files} skeletons, {bones_n} bones; {scaled} with a parent-space scale other than 1, largest |scale - 1| {largest:e}");
    println!("per skeleton, the largest position error relative to the distance from the origin, by rule:");
    for (k, r) in RULES.iter().enumerate() {
        let h = per[k];
        println!("{:>12} {:?}   largest 1 - |q.q| {:e}, position {:e}", format!("{r:?}"), h, worst[k].0, worst[k].1);
    }
    // The model's own parent-space poses against those of the animation skeleton it names.
    let models = Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None };
    let (mut pairs, mut compared, mut pos, mut rot, mut scale_off) = (0, 0, 0f32, 0f32, 0f32);
    let (mut same, mut same_scaled) = (0usize, 0usize);
    corpus.for_each(&models, |item| {
        let m = Model::parse(item.bytes).unwrap();
        let Some(sk) = m.nm_skeletons().unwrap().first().and_then(|n| by_name.get(n.as_str())) else { return };
        pairs += 1;
        for b in m.skeleton().unwrap() {
            let Some((_, t)) = sk.iter().find(|(n, _)| *n == b.name) else { continue };
            compared += 1;
            let d = (0..3).map(|i| (b.position[i] - t[i]).abs()).fold(0f32, f32::max);
            let dq = 1.0 - b.rotation.iter().zip(&t[4..]).map(|(a, c)| a * c).sum::<f32>().abs();
            same += usize::from(d < 1e-3 && dq < 1e-6);
            same_scaled += usize::from(d < 1e-3 && dq < 1e-6 && b.scale != 1.0);
            pos = pos.max((0..3).map(|i| (b.position[i] - t[i]).abs()).fold(0f32, f32::max));
            rot = rot.max(1.0 - b.rotation.iter().zip(&t[4..]).map(|(a, c)| a * c).sum::<f32>().abs());
            scale_off = scale_off.max((b.scale - t[3]).abs());
        }
    });
    println!("{pairs} models with their animation skeleton, {compared} bones by name: largest position difference {pos:e}, 1 - |q.q| {rot:e}, scale difference {scale_off:e}; {same} equal in position (1e-3) and rotation, {same_scaled} of them with a model scale other than 1 against the skeleton's 1");
}
