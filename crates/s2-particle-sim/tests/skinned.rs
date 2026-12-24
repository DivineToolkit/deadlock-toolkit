//! Particles of a snapshot that hang on the bones of a model. The numbers were run in the engine with the same snapshot.

mod common;

use std::f32::consts::FRAC_1_SQRT_2;
use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle::snapshot::Snapshot;
use s2_particle_sim::model::Bone;
use s2_particle_sim::{Attribute, Cell, ControlPoint, ModelShape, Pose, Sim, Transform};

const PLACES: [[f32; 3]; 5] = [[10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 10.0], [5.0, 5.0, 5.0], [1.0, 2.0, 3.0]];
const NONE: u16 = u16::MAX;

/// Four indices of 2 bytes, then the weights: the last one is not looked at.
fn five() -> Arc<Snapshot> {
    let bones = [[0, NONE, NONE, NONE], [1, NONE, NONE, NONE], [0, 1, NONE, NONE], [0, NONE, 1, NONE], [7, NONE, NONE, NONE]];
    let weights = [[1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.25, 0.75, 0.0], [0.5, 0.2, 0.3], [0.4, 0.0, 0.0]];
    let pair = |a: u16, b: u16| f32::from_bits(u32::from(a) | u32::from(b) << 16);
    let skinning = bones.into_iter().zip(weights).flat_map(|([a, b, c, d], [x, y, z])| [pair(a, b), pair(c, d), x, y, z, 0.0]).collect();
    snapshot(
        5,
        vec![
            ("position", "float3", PLACES.concat()),
            ("normal", "float3", [0.0, 0.0, 2.0].repeat(5)),
            ("radius", "float", vec![1.0, 2.0, 3.0, 4.0, 5.0]),
            ("skinning", "skinning", skinning),
        ],
    )
}

/// Two bones at the origin.
fn model() -> Arc<ModelShape> {
    let bone = |name: &str| Bone { name: name.into(), bind: Transform::IDENTITY };
    Arc::new(ModelShape { bones: vec![bone("b0"), bone("b1")], hitbox_sets: vec![] })
}

/// The bones at 100 and 200 along x, moved on, a quarter turn about z.
fn pose(moved: f32, scale: f32) -> Arc<Pose> {
    let bone = |x: f32| Transform { position: [x + moved, 0.0, 0.0], rotation: [0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2], scale };
    Arc::new(Pose { place: Transform::IDENTITY, bones: vec![bone(100.0), bone(200.0)], bounds: None })
}

fn skinned(more: Vec<(&str, Node)>) -> Node {
    class("C_INIT_InitSkinnedPositionFromCPSnapshot", [vec![("m_nSnapshotControlPointNumber", int(6))], more].concat())
}

fn effect_of(count: f64, inits: Vec<Node>, ops: Vec<Node>) -> Sim {
    let lists = vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(inits)), ("m_Operators", arr(ops))];
    let sim = sim(&effect(lists), 1);
    assert!(sim.program().report().is_exact(), "{:?}", sim.program().report());
    sim
}

/// One frame with the bones, moved by 0, or without them.
fn started(more: Vec<(&str, Node)>, ops: Vec<Node>, scale: Option<f32>) -> Sim {
    let mut sim = effect_of(5.0, vec![skinned(more)], ops);
    sim.set_snapshot(6, Some(five()));
    sim.set_point(0, ControlPoint::at([500.0, 0.0, 0.0]));
    if let Some(scale) = scale {
        assert!(sim.set_model(0, Some(model())) && sim.set_pose(0, pose(0.0, scale)));
    }
    sim.step(FRAME);
    sim
}

fn vectors(sim: &Sim, a: Attribute) -> Vec<[f32; 3]> {
    (0..sim.count()).map(|i| sim.particles().vector(a, i)).collect()
}

fn floats(sim: &Sim, a: Attribute) -> Vec<f32> {
    (0..sim.count()).map(|i| sim.particles().float(a, i)).collect()
}

#[track_caller]
fn near(sim: &Sim, a: Attribute, want: [[f32; 3]; 5]) {
    let have = vectors(sim, a);
    assert!(have.iter().flatten().zip(want.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-3), "{a}: {have:?}");
}

const CARRIED: [[f32; 3]; 5] = [[100.0, 10.0, 0.0], [190.0, 0.0, 0.0], [175.0, 0.0, 10.0], [106.0, 4.0, 4.0], [198.0, 1.0, 3.0]];

// 15FAA0
#[test]
fn without_a_model_the_places_are_those_of_the_file() {
    let sim = started(vec![("m_bSetNormal", yes()), ("m_bSetRadius", yes())], vec![], None);
    near(&sim, Attribute::POSITION, PLACES);
    near(&sim, Attribute::HITBOX_RELATIVE, PLACES);
    assert_eq!(floats(&sim, Attribute::RADIUS), [1.0, 2.0, 3.0, 4.0, 5.0]);
    // Of a snapshot without all that is asked for nothing is taken.
    let sim = started(vec![("m_bCopyAlpha", yes())], vec![], None);
    near(&sim, Attribute::POSITION, [[0.0; 3]; 5]);
}

// 15FAA0, A3F10
#[test]
fn new_particles_hang_on_the_bones() {
    let sim = started(vec![("m_bSetNormal", yes()), ("m_bSetRadius", yes())], vec![], Some(1.0));
    near(&sim, Attribute::POSITION, CARRIED);
    near(&sim, Attribute::PREVIOUS_POSITION, CARRIED);
    near(&sim, Attribute::NORMAL, [[0.0, 0.0, 1.0]; 5]);
    assert!(floats(&sim, Attribute::RADIUS).iter().zip([1.0, 2.0, 3.0, 3.2, 5.0]).all(|(a, b)| (a - b).abs() < 1e-5));
    assert_eq!(sim.particles().get(Attribute::BONES, 4), Cell::Bones([1, NONE, NONE, NONE]));
    let large = started(vec![], vec![], Some(2.0));
    near(&large, Attribute::POSITION, [[100.0, 20.0, 0.0], [180.0, 0.0, 0.0], [175.0, 0.0, 20.0], [102.0, 8.0, 8.0], [196.0, 2.0, 6.0]]);
    let rigid = started(vec![("m_bRigid", yes()), ("m_bSetNormal", yes())], vec![], Some(1.0));
    near(&rigid, Attribute::POSITION, [[0.0; 3]; 5]);
    near(&rigid, Attribute::NORMAL, [[0.0, 0.0, 2.0]; 5]);
}

// 15FAA0
#[test]
fn a_speed_goes_along_the_normal() {
    let speed = |more: Vec<(&'static str, Node)>| {
        let fields = vec![("m_bSetNormal", yes()), ("m_flMinNormalVelocity", num(64.0)), ("m_flMaxNormalVelocity", num(64.0))];
        started([fields, more].concat(), vec![], Some(1.0))
    };
    let still = started(vec![("m_bSetNormal", yes())], vec![], Some(1.0));
    let moving = speed(vec![]);
    let z = |sim: &Sim| vectors(sim, Attribute::PREVIOUS_POSITION).iter().map(|p| p[2]).collect::<Vec<_>>();
    assert!(z(&moving).iter().zip([3.2, 3.2, 13.2, 6.56, 6.2]).all(|(a, b)| (a - b).abs() < 1e-4), "{:?}", z(&moving));
    assert!(z(&speed(vec![("m_bIgnoreDt", yes())])).iter().zip([64.0, 64.0, 74.0, 55.2, 67.0]).all(|(a, b)| (a - b).abs() < 1e-3));
    // One draw for each particle, speed or none.
    assert_eq!(moving.random().queries(), still.random().queries());
    let raw = started(vec![], vec![], Some(1.0));
    assert_eq!(still.random().queries() - raw.random().queries(), 5);
}

// 15FAA0
#[test]
fn entries_go_round() {
    let entries = |more| {
        let mut sim = effect_of(7.0, vec![skinned(more)], vec![]);
        sim.set_snapshot(6, Some(five()));
        sim.step(FRAME);
        let number = |p: [f32; 3]| PLACES.iter().position(|q| *q == p).unwrap();
        vectors(&sim, Attribute::POSITION).into_iter().map(number).collect::<Vec<_>>()
    };
    assert_eq!(entries(vec![("m_nSnapShotStartPoint", int(3))]), [3, 4, 0, 1, 2, 3, 4]);
    assert_eq!(entries(vec![("m_flIncrement", num(2.0))]), [0, 2, 4, 1, 3, 0, 2]);
    assert_eq!(entries(vec![("m_flIncrement", num(2.0)), ("m_nFullLoopIncrement", int(1))]), [0, 2, 4, 2, 4, 2, 4]);
    assert_eq!(entries(vec![("m_nIndexType", s("SNAPSHOT_INDEX_DIRECT")), ("m_flReadIndex", num(8.0))]), [3; 7]);
}

fn moved(sim: &mut Sim, x: f32, scale: f32) {
    sim.set_pose(0, pose(x, scale));
    sim.step(FRAME);
}

// 1EF740
#[test]
fn the_rigid_operator_places_by_the_bones_of_now() {
    let op = || class("C_OP_SnapshotRigidSkinToBones", vec![("m_bTransformRadii", yes()), ("m_bTransformNormals", yes())]);
    let mut sim = started(vec![("m_bRigid", yes()), ("m_bSetNormal", yes()), ("m_bSetRadius", yes())], vec![op()], Some(2.0));
    moved(&mut sim, 48.0, 2.0);
    let places = [[148.0, 20.0, 0.0], [228.0, 0.0, 0.0], [223.0, 0.0, 20.0], [140.4, 8.0, 8.0], [244.0, 2.0, 6.0]];
    near(&sim, Attribute::POSITION, places);
    near(&sim, Attribute::PREVIOUS_POSITION, places);
    near(&sim, Attribute::NORMAL, [[0.0, 0.0, 1.0]; 5]);
    // From the radius at creation, so it does not grow from frame to frame.
    moved(&mut sim, 48.0, 2.0);
    assert!(floats(&sim, Attribute::RADIUS).iter().zip([2.0, 4.0, 6.0, 6.4, 10.0]).all(|(a, b)| (a - b).abs() < 1e-4));
    // Without a model all stay where the initializer left them.
    let sim = started(vec![("m_bRigid", yes())], vec![op()], None);
    near(&sim, Attribute::POSITION, [[0.0; 3]; 5]);
}

// 1F0740
#[test]
fn the_skin_operator_follows_the_bones() {
    let ends = vec![("m_flLifeTimeFadeStart", num(9.0)), ("m_flLifeTimeFadeEnd", num(9.0))];
    let mut sim = started(vec![], vec![class("C_OP_SnapshotSkinToBones", ends)], Some(1.0));
    let first = vectors(&sim, Attribute::POSITION);
    for x in [16.0, 32.0, 48.0] {
        moved(&mut sim, x, 1.0);
    }
    let last = vectors(&sim, Attribute::POSITION);
    let gone = |i: usize| last[i][0] - first[i][0];
    assert!((gone(0) - gone(1)).abs() < 1e-3 && (32.0..=48.0).contains(&gone(0).round()), "{first:?} {last:?}");
    // A point that jumps carries them along however old they are.
    let mut old =
        started(vec![], vec![class("C_OP_SnapshotSkinToBones", vec![("m_flLifeTimeFadeEnd", num(0.001)), ("m_flLifeTimeFadeStart", num(0.0))])], Some(1.0));
    moved(&mut old, 0.0, 1.0);
    let before = vectors(&old, Attribute::POSITION);
    moved(&mut old, 16.0, 1.0);
    assert_eq!(vectors(&old, Attribute::POSITION), before);
    old.set_point(0, ControlPoint::at([900.0, 0.0, 0.0]));
    moved(&mut old, 32.0, 1.0);
    assert!((vectors(&old, Attribute::POSITION)[0][0] - before[0][0] - 16.0).abs() < 1e-3);
}

// 20B890
#[test]
fn an_operator_moves_to_the_entries_on_the_bones() {
    let op = class("C_OP_MovementSkinnedPositionFromCPSnapshot", vec![("m_nSnapshotControlPointNumber", int(6)), ("m_flInterpolation", num(0.5))]);
    let mut sim = effect_of(5.0, vec![], vec![op]);
    sim.set_snapshot(6, Some(five()));
    sim.set_model(0, Some(model()));
    sim.set_pose(0, pose(0.0, 1.0));
    sim.step(FRAME);
    let share = sim.particles().vector(Attribute::POSITION, 0)[0] / 100.0;
    assert!([0.5, 0.75].contains(&share), "{share}");
    near(&sim, Attribute::POSITION, CARRIED.map(|p| p.map(|v| v * share)));
    near(&sim, Attribute::HITBOX_RELATIVE, PLACES);
}

// 15FAA0
#[test]
fn a_new_particle_takes_on_the_speed_of_its_bones() {
    let stream = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(1.0 / f64::from(FRAME)))]);
    let play = |most: f64| {
        let init = skinned(vec![("m_flBoneVelocity", num(0.5)), ("m_flBoneVelocityMax", num(most))]);
        let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![stream.clone()])), ("m_Initializers", arr(vec![init]))]), 1);
        sim.set_snapshot(6, Some(five()));
        sim.set_model(0, Some(model()));
        (0..3u8).for_each(|k| moved(&mut sim, f32::from(k) * 16.0, 1.0));
        let (p, last) = (sim.particles(), sim.count() - 1);
        p.vector(Attribute::POSITION, last)[0] - p.vector(Attribute::PREVIOUS_POSITION, last)[0]
    };
    assert!((play(0.0) - 8.0).abs() < 1e-2, "{}", play(0.0));
    assert!((play(64.0) - 64.0 * FRAME).abs() < 1e-3, "{}", play(64.0));
}
