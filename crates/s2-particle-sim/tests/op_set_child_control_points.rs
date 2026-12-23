//! `C_OP_SetChildControlPoints`, `1DF970`; the numbers are also what the engine gives for a parent and children
//! linked by hand.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::{ControlPoint, Sim};

const STEP: f32 = 0.0625;

/// Particle `n` sits at x = 10n (the engine counts twice the number here) and falls up.
fn parent(mut fields: Vec<(&str, Node)>, moves_first: bool) -> ParticleFile {
    let number = obj(vec![("m_nType", s("PF_TYPE_PARTICLE_NUMBER")), ("m_nMapType", s("PF_MAP_TYPE_MULT")), ("m_flMultFactor", num(5.0))]);
    let at = obj(vec![
        ("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")),
        ("m_FloatComponentX", number),
        ("m_FloatComponentY", num(0.0)),
        ("m_FloatComponentZ", num(0.0)),
    ]);
    let place = class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", at)]);
    let keep = class(
        "C_INIT_InitVec",
        vec![("m_nOutputField", int(2)), ("m_InputValue", obj(vec![("m_nType", s("PVEC_TYPE_PARTICLE_VECTOR")), ("m_nVectorAttribute", int(0))]))],
    );
    let fall = class("C_OP_BasicMovement", vec![("m_Gravity", nums(&[0.0, 0.0, 256.0]))]);
    fields.insert(0, ("m_nNumControlPoints", int(3)));
    let mine = class("C_OP_SetChildControlPoints", fields);
    let operators = if moves_first { vec![fall, mine] } else { vec![mine, fall] };
    effect(vec![
        ("m_nMaxParticles", int(16)),
        ("m_flConstantLifespan", num(100.0)),
        ("m_Emitters", arr(vec![burst(3.0)])),
        ("m_Initializers", arr(vec![place, keep])),
        ("m_Operators", arr(operators)),
        ("m_Children", arr(vec![obj(vec![("m_ChildRef", res("a"))])])),
    ])
}

fn run(fields: Vec<(&str, Node)>, moves_first: bool) -> Sim {
    let child = effect(vec![("m_nMaxParticles", int(4))]);
    let mut sim = play(&vec![("root", parent(fields, moves_first)), ("a", child)]);
    sim.step(STEP);
    sim
}

fn point(sim: &Sim, i: usize) -> ControlPoint {
    sim.systems()[1].points().get(i)
}

fn places(sim: &Sim, from: usize, n: usize) -> Vec<[f32; 3]> {
    (from..from + n).map(|i| point(sim, i).position).collect()
}

fn yes() -> Node {
    Node::new(s2_kv3::WireType::True, s2_kv3::Val::None)
}

#[test]
fn the_points_go_to_the_particles_in_turn() {
    let sim = run(vec![("m_nFirstControlPoint", int(2))], true);
    assert_eq!(places(&sim, 2, 4), [[0.0, 0.0, 1.0], [10.0, 0.0, 1.0], [20.0, 0.0, 1.0], [0.0; 3]]);
}

#[test]
fn a_point_is_where_the_particle_was_when_the_operator_ran() {
    let sim = run(vec![], false);
    assert_eq!(places(&sim, 0, 2), [[0.0; 3], [10.0, 0.0, 0.0]]);
}

#[test]
fn no_more_points_than_particles_are_left_and_the_order_can_be_reversed() {
    let reverse = run(vec![("m_nFirstSourcePoint", num(1.0)), ("m_bReverse", yes())], true);
    assert_eq!(places(&reverse, 0, 3), [[10.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0; 3]]);
}

#[test]
fn the_source_is_a_number_of_the_system() {
    let radius = || obj(vec![("m_nType", s("PF_TYPE_PARTICLE_FLOAT")), ("m_nScalarAttribute", int(3))]);
    let sim = run(vec![("m_nFirstSourcePoint", radius())], true);
    assert_eq!(places(&sim, 0, 3), [[0.0, 0.0, 1.0], [10.0, 0.0, 1.0], [20.0, 0.0, 1.0]]);
}

// 1DFFF3
#[test]
fn a_source_far_below_0_sets_nothing() {
    let sim = run(vec![("m_nFirstControlPoint", int(2)), ("m_nFirstSourcePoint", num(-4e9))], true);
    assert!(!sim.systems()[1].points().is_given(2));
}

#[test]
fn points_past_the_last_one_are_left_out() {
    let sim = run(vec![("m_nFirstControlPoint", int(62))], true);
    assert_eq!(places(&sim, 62, 2), [[0.0, 0.0, 1.0], [10.0, 0.0, 1.0]]);
}

#[test]
fn another_group_is_left_alone() {
    let sim = run(vec![("m_nChildGroupID", int(3))], true);
    assert_eq!(places(&sim, 0, 3), [[0.0; 3]; 3]);
}

#[test]
fn a_point_can_be_turned_the_way_its_particle_moves() {
    let sim = run(vec![("m_bSetOrientation", yes())], true);
    let p = point(&sim, 1);
    assert_eq!([p.forward, p.left, p.up], [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]]);
}
