//! The composed bind pose of every game model against the inverse bind poses its meshes store.
//!
//! cargo test -p s2-model --release --test pose -- --ignored --nocapture

use std::collections::BTreeMap;

use s2_model::Model;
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

#[test]
#[ignore = "reads the installed game"]
fn bind_pose_times_stored_inverse_is_identity() {
    let Some(corpus) = Corpus::open() else { return };
    let mut gate = Report::default();
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    let (mut worst_rot, mut worst_pos) = (0f32, 0f32);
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
                // Float error grows along long chains: 1e-2 units plus 1e-4 of the distance from the origin.
                let pos = (0..3).map(|r| id[4 * r + 3].abs()).fold(0.0, f32::max);
                worst_rot = worst_rot.max(rot);
                worst_pos = worst_pos.max(pos / size);
                if rot > 1e-3 || pos > 1e-2 + 1e-4 * size {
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
    println!("largest error: rotation {worst_rot:e}, position {worst_pos:e} of the distance from the origin (at least 1)");
    println!("\n## composed bind pose times the stored inverse is identity\n");
    gate.print();
    gate.assert_all_pass();
}
