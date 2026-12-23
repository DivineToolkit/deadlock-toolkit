//! `C_INIT_CreateOnModel` with a small model, and without one.

mod common;

use std::f32::consts::FRAC_1_SQRT_2;
use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::model::{Bone, Hitbox, HitboxSet, HitboxShape};
use s2_particle_sim::{Attribute, ControlPoint, ModelShape, Pose, Sim, Transform};

/// A quarter turn about z.
const TURNED: [f32; 4] = [0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2];

/// A hitbox of no size at (0, 0, 60) and one 4 wide at (10, 0, 0).
fn model() -> Arc<ModelShape> {
    let bone = |name: &str, position| Bone { name: name.into(), bind: Transform { position, ..Transform::IDENTITY } };
    let hitbox = |bone: &str, half: f32| Hitbox { bone: bone.into(), shape: HitboxShape::Box { mins: [-half; 3], maxs: [half; 3] } };
    Arc::new(ModelShape {
        bones: vec![bone("head", [0.0, 0.0, 60.0]), bone("hand", [10.0, 0.0, 0.0])],
        hitbox_sets: vec![HitboxSet { name: "default".into(), boxes: vec![hitbox("head", 0.0), hitbox("hand", 2.0)] }],
    })
}

fn at(position: [f32; 3], rotation: [f32; 4]) -> Transform {
    Transform { position, rotation, scale: 1.0 }
}

fn stand(sim: &mut Sim, position: [f32; 3], rotation: [f32; 4]) {
    assert!(sim.set_pose(0, Arc::new(Pose::rest(&model(), at(position, rotation)))));
}

fn on_model(mut fields: Vec<(&str, Node)>) -> Node {
    let point = obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(0))]);
    fields.push(("m_transformInput", point));
    class("C_INIT_CreateOnModel", fields)
}

/// Two particles, with these functions.
fn two(system: Vec<(&str, Node)>, create: Vec<(&str, Node)>, operators: Vec<Node>) -> Sim {
    let inits = vec![init(Attribute::LIFETIME, num(9.0)), on_model(create)];
    let mut all = vec![("m_Emitters", arr(vec![burst(2.0)])), ("m_Initializers", arr(inits)), ("m_Operators", arr(operators))];
    all.extend(system);
    let mut sim = sim(&effect(all), 1);
    sim.set_point(0, ControlPoint::at([10.0, 20.0, 30.0]));
    sim
}

fn with_model(create: Vec<(&str, Node)>, operators: Vec<Node>) -> Sim {
    let mut sim = two(vec![], create, operators);
    assert!(sim.set_model(0, Some(model())));
    sim
}

fn position(sim: &Sim, i: usize) -> [f32; 3] {
    sim.particles().vector(Attribute::POSITION, i)
}

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4), "{a:?} is not {b:?}");
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

const HAND: (&str, f64) = ("m_nDesiredHitbox", 1.0);

fn hand() -> Vec<(&'static str, Node)> {
    vec![(HAND.0, num(HAND.1))]
}

/// Middle of the hitbox.
fn middle() -> Vec<(&'static str, Node)> {
    vec![(HAND.0, num(HAND.1)), ("m_vecHitBoxScale", nums(&[0.0; 3]))]
}

#[test]
fn without_a_model_the_bounds_are_a_point_at_the_origin() {
    let mut sim = two(vec![], vec![], vec![]);
    sim.step(FRAME);
    assert_eq!((position(&sim, 0), position(&sim, 1)), ([0.0; 3], [0.0; 3]));
    // One draw for the hitbox and three for the place, though it does not matter.
    assert_eq!(sim.random().queries(), 8);
}

#[test]
fn without_bounds_either_all_are_at_the_transform() {
    let mut sim = two(vec![("m_bShouldHitboxesFallbackToRenderBounds", Node::new(s2_kv3::WireType::False, s2_kv3::Val::None))], vec![], vec![]);
    sim.step(FRAME);
    assert_eq!((position(&sim, 0), position(&sim, 1), sim.random().queries()), ([10.0, 20.0, 30.0], [10.0, 20.0, 30.0], 0));
}

#[test]
fn particles_start_in_the_hitbox_where_the_pose_has_it() {
    let mut sim = with_model(hand(), vec![]);
    stand(&mut sim, [100.0, 0.0, 0.0], TURNED);
    sim.step(FRAME);
    for i in 0..2 {
        // The hand is at (100, 10, 0) now.
        assert!(sub(position(&sim, i), [100.0, 10.0, 0.0]).iter().all(|d| d.abs() <= 2.0001), "{:?}", position(&sim, i));
        assert_eq!(sim.particles().int(Attribute::HITBOX, i), 1);
    }
    assert_ne!(position(&sim, 0), position(&sim, 1));
}

#[test]
fn a_model_without_a_pose_stands_at_its_point() {
    let mut sim = with_model(middle(), vec![]);
    sim.step(FRAME);
    close(position(&sim, 0), [20.0, 20.0, 30.0]);
}

#[test]
fn a_control_point_can_name_the_hitbox() {
    let mut sim = with_model(vec![("m_nHitboxValueFromControlPointIndex", int(3)), ("m_nDesiredHitbox", num(1.0))], vec![]);
    sim.set_point(3, ControlPoint::at([0.0; 3]));
    sim.step(FRAME);
    assert_eq!(position(&sim, 0), [10.0, 20.0, 90.0]);
}

#[test]
fn particles_take_over_the_speed_of_the_bone() {
    let run = |max: f64| {
        let emitter = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(60.0))]);
        let create = [middle(), vec![("m_flBoneVelocity", num(1.0)), ("m_flMaxBoneVelocity", num(max))]].concat();
        let inits = vec![init(Attribute::LIFETIME, num(9.0)), on_model(create)];
        // An operator that reads the position of before, so that there is one.
        let keeps = class("C_OP_BasicMovement", vec![]);
        let file = effect(vec![("m_Emitters", arr(vec![emitter])), ("m_Initializers", arr(inits)), ("m_Operators", arr(vec![keeps]))]);
        let mut sim = sim(&file, 1);
        sim.set_model(0, Some(model()));
        for k in 0..6 {
            stand(&mut sim, [6.0 * k as f32, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
            sim.step(FRAME);
        }
        let i = sim.count() - 1;
        sub(position(&sim, i), sim.particles().vector(Attribute::PREVIOUS_POSITION, i))
    };
    // 6 in each frame, and at most 60 in a second.
    let (all, most) = (run(0.0), run(60.0));
    assert!((all[0] - 6.0).abs() < 1e-3 && (most[0] - 1.0).abs() < 1e-3, "{all:?} {most:?}");
}
