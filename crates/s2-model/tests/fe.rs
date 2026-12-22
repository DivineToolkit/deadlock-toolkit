//! Every cloth simulation model of the installed game: typed read, counts that must agree, and every field
//! against the plain KV3 value read separately.
//!
//! cargo test -p s2-model --release --test fe -- --ignored --nocapture

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::collections::BTreeMap;
use std::time::Instant;

use s2_kv3::Value;
use s2_model::{FeModel, Model};
use s2_testkit::{Corpus, Filter, Item, Report};

// MurmurHash2 as the engine hashes names, written out here so the test does not lean on the crate.
fn murmur2(data: &[u8], seed: u32) -> u32 {
    const M: u32 = 0x5BD1_E995;
    let mut h = seed ^ (data.len() as u32);
    let (chunks, tail) = data.as_chunks::<4>();
    for c in chunks {
        let k = u32::from_le_bytes(*c).wrapping_mul(M);
        h = h.wrapping_mul(M) ^ (k ^ (k >> 24)).wrapping_mul(M);
    }
    if !tail.is_empty() {
        for (i, &b) in tail.iter().enumerate() {
            h ^= u32::from(b) << (8 * i);
        }
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^ (h >> 15)
}

fn arr<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_array).unwrap_or(&[])
}

fn f(v: &Value) -> f32 {
    v.as_f64().unwrap() as f32
}

fn u(v: &Value) -> i64 {
    v.as_i64().unwrap()
}

fn fs(v: &Value) -> Vec<f32> {
    v.as_array().unwrap().iter().map(f).collect()
}

// Each typed field against the KV3 value it came from.
fn same(fe: &FeModel, v: &Value) -> Result<(), String> {
    let eq = |name: &str, ok: bool| if ok { Ok(()) } else { Err(format!("{name} differs")) };
    eq("m_CtrlName", fe.ctrl_name.iter().map(String::as_str).eq(arr(v, "m_CtrlName").iter().map(|x| x.as_str().unwrap())))?;
    eq("m_CtrlHash", fe.ctrl_hash.iter().map(|&x| i64::from(x)).eq(arr(v, "m_CtrlHash").iter().map(u)))?;
    let scalars = [
        ("m_nNodeCount", i64::from(fe.node_count)),
        ("m_nStaticNodes", i64::from(fe.static_nodes)),
        ("m_nRotLockStaticNodes", i64::from(fe.rot_lock_static_nodes)),
        ("m_nFirstPositionDrivenNode", i64::from(fe.first_position_driven_node)),
        ("m_nStaticNodeFlags", i64::from(fe.static_node_flags)),
        ("m_nDynamicNodeFlags", i64::from(fe.dynamic_node_flags)),
        ("m_nExtraIterations", i64::from(fe.extra_iterations)),
        ("m_nExtraGoalIterations", i64::from(fe.extra_goal_iterations)),
    ];
    for (k, x) in scalars {
        eq(k, v.get(k).map(u) == Some(x))?;
    }
    eq("m_flDefaultGravityScale", v.get("m_flDefaultGravityScale").map(f) == Some(fe.default_gravity_scale))?;
    eq("m_flAddWorldCollisionRadius", v.get("m_flAddWorldCollisionRadius").map(f) == Some(fe.add_world_collision_radius))?;
    eq("m_InitPose", fe.init_pose.iter().map(|p| [p.position.as_slice(), &[p.scale], &p.rotation].concat()).eq(arr(v, "m_InitPose").iter().map(fs)))?;
    eq("m_SkelParents", fe.skel_parents.iter().map(|&x| i64::from(x)).eq(arr(v, "m_SkelParents").iter().map(u)))?;
    for (k, got) in [("m_NodeInvMasses", &fe.node_inv_masses), ("m_NodeCollisionRadii", &fe.node_collision_radii), ("m_DynNodeFriction", &fe.dyn_node_friction)]
    {
        eq(k, got.iter().copied().eq(arr(v, k).iter().map(f)))?;
    }
    for (k, got) in [("m_TreeParents", &fe.tree_parents), ("m_TreeCollisionMasks", &fe.tree_collision_masks), ("m_FreeNodes", &fe.free_nodes)] {
        eq(k, got.iter().map(|&x| i64::from(x)).eq(arr(v, k).iter().map(u)))?;
    }
    eq(
        "m_TreeChildren",
        fe.tree_children
            .iter()
            .map(|c| c.map(i64::from).to_vec())
            .eq(arr(v, "m_TreeChildren").iter().map(|c| arr(c, "nChild").iter().map(u).collect::<Vec<_>>())),
    )?;
    let g = |o: &Value, k: &str| f(o.get(k).unwrap());
    let n = |o: &Value, k: &str| u(o.get(k).unwrap());
    let nn = |o: &Value| arr(o, "nNode").iter().map(u).collect::<Vec<_>>();
    eq(
        "m_NodeIntegrator",
        fe.node_integrator.iter().map(|x| [x.point_damping, x.animation_force_attraction, x.animation_vertex_attraction, x.gravity]).eq(arr(
            v,
            "m_NodeIntegrator",
        )
        .iter()
        .map(|o| [g(o, "flPointDamping"), g(o, "flAnimationForceAttraction"), g(o, "flAnimationVertexAttraction"), g(o, "flGravity")])),
    )?;
    eq(
        "m_Rods",
        fe.rods
            .iter()
            .map(|r| (r.node.map(i64::from).to_vec(), [r.max_dist, r.min_dist, r.weight0, r.relaxation_factor]))
            .eq(arr(v, "m_Rods").iter().map(|o| (nn(o), [g(o, "flMaxDist"), g(o, "flMinDist"), g(o, "flWeight0"), g(o, "flRelaxationFactor")]))),
    )?;
    eq(
        "m_AnimStrayRadii",
        fe.anim_stray_radii
            .iter()
            .map(|r| (r.node.map(i64::from).to_vec(), [r.max_dist, r.relaxation_factor]))
            .eq(arr(v, "m_AnimStrayRadii").iter().map(|o| (nn(o), [g(o, "flMaxDist"), g(o, "flRelaxationFactor")]))),
    )?;
    eq(
        "m_ReverseOffsets",
        fe.reverse_offsets
            .iter()
            .map(|r| (r.offset.to_vec(), [i64::from(r.bone_ctrl), i64::from(r.target_node)]))
            .eq(arr(v, "m_ReverseOffsets").iter().map(|o| (fs(o.get("vOffset").unwrap()), [n(o, "nBoneCtrl"), n(o, "nTargetNode")]))),
    )?;
    eq(
        "m_NodeBases",
        fe.node_bases.iter().map(|b| ([b.node, b.node_x[0], b.node_x[1], b.node_y[0], b.node_y[1]].map(i64::from), b.q_adjust.to_vec())).eq(arr(
            v,
            "m_NodeBases",
        )
        .iter()
        .map(|o| ([n(o, "nNode"), n(o, "nNodeX0"), n(o, "nNodeX1"), n(o, "nNodeY0"), n(o, "nNodeY1")], fs(o.get("qAdjust").unwrap())))),
    )?;
    eq(
        "m_CtrlOffsets",
        fe.ctrl_offsets
            .iter()
            .map(|c| (c.offset.to_vec(), [i64::from(c.ctrl_parent), i64::from(c.ctrl_child)]))
            .eq(arr(v, "m_CtrlOffsets").iter().map(|o| (fs(o.get("vOffset").unwrap()), [n(o, "nCtrlParent"), n(o, "nCtrlChild")]))),
    )?;
    let rigid = |o: &Value| [n(o, "nNode"), n(o, "nCollisionMask"), n(o, "nVertexMapIndex"), n(o, "nFlags")];
    eq(
        "m_TaperedCapsuleRigids",
        fe.tapered_capsule_rigids
            .iter()
            .map(|c| ([c.sphere[0].to_vec(), c.sphere[1].to_vec()].concat(), [c.node, c.collision_mask, c.vertex_map_index, c.flags].map(i64::from)))
            .eq(arr(v, "m_TaperedCapsuleRigids").iter().map(|o| (arr(o, "vSphere").iter().flat_map(fs).collect::<Vec<_>>(), rigid(o)))),
    )?;
    eq(
        "m_SphereRigids",
        fe.sphere_rigids.iter().map(|s| (s.sphere.to_vec(), [s.node, s.collision_mask, s.vertex_map_index, s.flags].map(i64::from))).eq(arr(
            v,
            "m_SphereRigids",
        )
        .iter()
        .map(|o| (fs(o.get("vSphere").unwrap()), rigid(o)))),
    )?;
    eq(
        "m_DynNodeWindBases",
        fe.dyn_node_wind_bases
            .iter()
            .map(|w| [w.node_x[0], w.node_x[1], w.node_y[0], w.node_y[1]].map(i64::from))
            .eq(arr(v, "m_DynNodeWindBases").iter().map(|o| [n(o, "nNodeX0"), n(o, "nNodeX1"), n(o, "nNodeY0"), n(o, "nNodeY1")])),
    )?;
    Ok(())
}

// What the game's files show about node order, names and the collision tree.
fn meaning(fe: &FeModel, m: &Model<'_>) -> Result<(), String> {
    let statics = usize::from(fe.static_nodes);
    if fe.node_inv_masses.iter().enumerate().any(|(i, &w)| (w > 0.0) == (i < statics)) {
        return Err("a static node with mass or a dynamic node without".into());
    }
    for (i, (name, &h)) in fe.ctrl_name.iter().zip(&fe.ctrl_hash).enumerate() {
        if h != murmur2(name.to_ascii_lowercase().as_bytes(), 0x3141_5926) {
            return Err(format!("node {i} {name}: hash is not of the lowercased name"));
        }
    }
    let bones = m.skeleton().map_err(|e| e.to_string())?;
    for (name, b) in fe.ctrl_name.iter().zip(fe.node_bones(&bones)) {
        if !name.starts_with('$') && b.is_none() {
            return Err(format!("node {name} is no bone of the skeleton"));
        }
    }
    let d = fe.len() - statics;
    if d > 0 && (fe.tree_parents.iter().take(d).any(|&p| usize::from(p) < d && d > 1) || fe.tree_parents.last() != Some(&u16::MAX)) {
        return Err("collision tree not leaves first, root last".into());
    }
    Ok(())
}

#[derive(Default)]
struct Gate {
    read: Report,
    check: Report,
    leaves: Report,
    meaning: Report,
    n: BTreeMap<String, usize>,
}

fn model(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    let Some(p) = m.physics() else { return };
    let doc = s2_kv3::decode(p).unwrap();
    let root = doc.root.to_value();
    let plain = root.get("m_pFeModel").filter(|v| !matches!(v, Value::Null));
    *g.n.entry(format!("PHYS with m_pFeModel {}", plain.is_some())).or_default() += 1;
    let fe = match m.fe_model() {
        Ok(Some(fe)) => fe,
        Ok(None) if plain.is_none() => return,
        Ok(None) => return g.read.fail("vmdl_c", item.path, "read as none"),
        Err(e) => return g.read.fail("vmdl_c", item.path, &e.to_string()),
    };
    let plain = plain.unwrap();
    g.read.pass("vmdl_c");
    let keys = plain.as_object().map_or(0, <[(String, Value)]>::len);
    for k in [format!("KV3 {:?}", doc.header.version), format!("structure with {keys} keys"), format!("hero model {}", item.path.starts_with("models/heroes"))]
    {
        *g.n.entry(k).or_default() += 1;
    }
    for (k, on) in [
        ("m_NodeCollisionRadii", !fe.node_collision_radii.is_empty()),
        ("m_DynNodeFriction", !fe.dyn_node_friction.is_empty()),
        ("m_NodeBases", !fe.node_bases.is_empty()),
        ("m_AnimStrayRadii", !fe.anim_stray_radii.is_empty()),
        ("m_ReverseOffsets", !fe.reverse_offsets.is_empty()),
        ("m_TaperedCapsuleRigids", !fe.tapered_capsule_rigids.is_empty()),
        ("m_SphereRigids", !fe.sphere_rigids.is_empty()),
        ("m_FreeNodes", !fe.free_nodes.is_empty()),
    ] {
        *g.n.entry(format!("{k} filled {on}")).or_default() += 1;
    }
    *g.n.entry("nodes".into()).or_default() += fe.len();
    *g.n.entry("dynamic nodes".into()).or_default() += fe.len() - usize::from(fe.static_nodes);
    *g.n.entry("rods".into()).or_default() += fe.rods.len();
    match fe.check() {
        Ok(()) => g.check.pass("vmdl_c"),
        Err(e) => g.check.fail("vmdl_c", item.path, &e.to_string()),
    }
    match same(&fe, plain) {
        Ok(()) => g.leaves.pass("vmdl_c"),
        Err(e) => g.leaves.fail("vmdl_c", item.path, &e),
    }
    match meaning(&fe, m) {
        Ok(()) => g.meaning.pass("vmdl_c"),
        Err(e) => g.meaning.fail("vmdl_c", item.path, &e),
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_cloth_model_reads_and_agrees() {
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
        println!("{n:>8}  {k}");
    }
    for (name, r) in [
        ("cloth model reads", &g.read),
        ("counts and indices agree", &g.check),
        ("every field equals its KV3 value", &g.leaves),
        ("static nodes, hashes, bone names, tree order", &g.meaning),
    ] {
        println!("\n## {name}\n");
        r.print();
    }
    for r in [&g.read, &g.check, &g.leaves, &g.meaning] {
        r.assert_all_pass();
    }
}
