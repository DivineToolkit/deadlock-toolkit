//! Positions, joints and weights of every vertex buffer of every game model.
//!
//! cargo test -p s2-model --features mesh --release --test skin -- --ignored --nocapture

#![cfg(feature = "mesh")]
#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::collections::BTreeMap;
use std::time::Instant;

use s2_model::{BufferAt, BufferList, MeshBone, Model, Vertices};
use s2_testkit::{Corpus, Filter, Item, Report};

#[derive(Default)]
struct Gate {
    decode: Report,
    weights: Report,
    joints: Report,
    bounds: Report,
    remap: Report,
    n: BTreeMap<String, usize>,
    // Weighted influences inside their bone's box, and the same with the weights read in reverse order.
    boxes: [u64; 3],
}

impl Gate {
    fn count(&mut self, k: impl Into<String>, by: usize) {
        *self.n.entry(k.into()).or_default() += by;
    }
}

// A model-space point inside a mesh bone's box (`m_bbox`: centre and half size, in bone space).
fn inside(b: &MeshBone, p: [f32; 3]) -> bool {
    let r = &b.inv_bind_pose;
    let q = [0, 1, 2].map(|i| r[4 * i] * p[0] + r[4 * i + 1] * p[1] + r[4 * i + 2] * p[2] + r[4 * i + 3]);
    (0..3).all(|i| (q[i] - b.center[i]).abs() <= b.size[i] * 1.01 + 0.01)
}

fn buffer(g: &mut Gate, item: &Item<'_>, m: &Model<'_>, at: BufferAt, mesh: usize, label: &str) {
    let v: Vertices = match m.vertices(at) {
        Ok(v) => v,
        Err(e) => return g.decode.fail(label, item.path, &e.to_string()),
    };
    g.decode.pass(label);
    g.count(format!("layout {label}"), 1);
    g.count("vertices", v.len());
    let me = m.mesh(mesh).unwrap();
    let sk = me.skeleton().unwrap();
    let names: Vec<String> = m.skeleton().unwrap().into_iter().map(|b| b.name).collect();
    let model_bones = names.len();
    // Weights.
    let k = v.influences;
    if k > 1 {
        // Half a step of an 8-bit weight; 16-bit weights would be finer still.
        let bad = (0..v.len()).find(|&i| (v.weights[i * k..(i + 1) * k].iter().sum::<f32>() - 1.0).abs() > 0.5 / 255.0);
        match bad {
            None => g.weights.pass(label),
            Some(i) => g.weights.fail(label, item.path, &format!("vertex {i}: {:?}", &v.weights[i * k..(i + 1) * k])),
        }
    }
    // Every weighted joint is a bone of the mesh and, through the remapping table, of the model.
    if k > 0 {
        let mut bad = None;
        for i in 0..v.len() {
            for s in 0..k {
                let (j, w) = (v.joints[i * k + s], v.weights[i * k + s]);
                if w == 0.0 {
                    continue;
                }
                let local = usize::from(j) < sk.bones.len();
                let bone = v.bone(j);
                if !local || bone.is_none_or(|b| b >= model_bones) {
                    bad = Some(format!("vertex {i} slot {s}: joint {j}, mesh bones {}, maps to {bone:?} of {model_bones}", sk.bones.len()));
                }
                // The mesh's bone and the model's bone carry one name.
                let named = bone.and_then(|b| names.get(b).cloned());
                if local && named.as_deref() != sk.bones.get(usize::from(j)).map(|b| b.name.as_str()) {
                    bad = Some(format!("vertex {i} slot {s}: joint {j} names differ"));
                }
                if let Some(b) = sk.bones.get(usize::from(j)) {
                    g.boxes[0] += 1;
                    g.boxes[1] += u64::from(inside(b, v.positions[i]));
                    let r = v.joints[i * k + (k - 1 - s)];
                    g.boxes[2] += u64::from(sk.bones.get(usize::from(r)).is_some_and(|b| inside(b, v.positions[i])));
                }
                if bad.is_some() {
                    break;
                }
            }
            if bad.is_some() {
                break;
            }
        }
        match bad {
            None => g.joints.pass(label),
            Some(why) => g.joints.fail(label, item.path, &why),
        }
    }
    // Positions inside the mesh's stored bounds.
    let objects = me.scene_objects().unwrap();
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for o in &objects {
        for i in 0..3 {
            lo[i] = lo[i].min(o.min[i]);
            hi[i] = hi[i].max(o.max[i]);
        }
    }
    let slack = (0..3).map(|i| hi[i] - lo[i]).fold(0f32, f32::max) * 1e-3 + 1e-3;
    match v.positions.iter().find(|p| (0..3).any(|i| !(p[i] >= lo[i] - slack && p[i] <= hi[i] + slack))) {
        None => g.bounds.pass(label),
        Some(p) => g.bounds.fail(label, item.path, &format!("{p:?} outside {lo:?}..{hi:?}")),
    }
}

// A mesh's run against the other thing that says which bone is which, the two skeletons' names. A run may go on
// past the mesh's last bone.
fn remap(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    let names: Vec<String> = m.skeleton().unwrap().into_iter().map(|b| b.name).collect();
    for i in 0..m.mesh_count() {
        let Ok(sk) = m.mesh(i).unwrap().skeleton() else { continue };
        let run = m.mesh_remap(i).unwrap();
        let by_table: Vec<Option<&str>> = run.iter().map(|b| b.and_then(|b| names.get(b)).map(String::as_str)).collect();
        let by_name: Vec<Option<&str>> = sk.bones.iter().map(|b| names.iter().find(|n| **n == b.name).map(String::as_str)).collect();
        if by_table.starts_with(&by_name) {
            g.remap.pass("mesh");
        } else {
            let at = by_table.iter().zip(&by_name).position(|(a, b)| a != b);
            g.remap.fail("mesh", item.path, &format!("mesh {i}: {} and {} bones, first difference {at:?}", by_table.len(), by_name.len()));
        }
    }
}

fn model(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    remap(g, item, m);
    for b in m.buffers().unwrap() {
        let mesh = match b.at {
            BufferAt::List { mesh, list: BufferList::Vertex, .. } | BufferAt::Vbib { mesh, index: false, .. } => mesh,
            _ => continue,
        };
        let Some(l) = &b.layout else { continue };
        let name = |e: &s2_model::VertexElement| e.format.name().unwrap_or("?").to_owned();
        let find = |s: &[&str]| l.elements.iter().find(|e| s.iter().any(|n| e.semantic.eq_ignore_ascii_case(n))).map(name);
        let label = format!(
            "{} {} {}",
            find(&["POSITION"]).unwrap_or_else(|| "-".into()),
            find(&["BLENDINDICES"]).unwrap_or_else(|| "-".into()),
            find(&["BLENDWEIGHT", "BLENDWEIGHTS"]).unwrap_or_else(|| "-".into())
        );
        buffer(g, item, m, b.at, mesh, &label);
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_vertex_buffer_decodes_its_skinning() {
    let Some(corpus) = Corpus::open() else { return };
    let mut g = Gate::default();
    let filter = Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None };
    let start = Instant::now();
    let mut files = 0;
    corpus.for_each(&filter, |item| {
        files += 1;
        let m = Model::parse(item.bytes).unwrap();
        model(&mut g, item, &m);
    });
    println!("{files} models in {:.1} s", start.elapsed().as_secs_f64());
    for (k, n) in &g.n {
        println!("{n:>10}  {k}");
    }
    let [all, ok, rev] = g.boxes;
    println!("weighted influences inside their bone's box: {ok} of {all}; with the weights read in reverse order: {rev}");
    for (name, r) in [
        ("positions, joints and weights decode", &g.decode),
        ("weights sum to 1 within the stored precision", &g.weights),
        ("every weighted joint is a bone of the mesh and the model", &g.joints),
        ("positions inside the mesh bounds", &g.bounds),
        ("each mesh bone maps to the model bone of its name", &g.remap),
    ] {
        println!("\n## {name}\n");
        r.print();
    }
    for r in [&g.decode, &g.weights, &g.joints, &g.bounds, &g.remap] {
        r.assert_all_pass();
    }
}
