//! `C_OP_SetPerChildControlPoint`, `1E1300`; the numbers are also what the engine gives for a parent and children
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
    let mine = class("C_OP_SetPerChildControlPoint", fields);
    let operators = if moves_first { vec![fall, mine] } else { vec![mine, fall] };
    effect(vec![
        ("m_nMaxParticles", int(16)),
        ("m_flConstantLifespan", num(100.0)),
        ("m_Emitters", arr(vec![burst(3.0)])),
        ("m_Initializers", arr(vec![place, keep])),
        ("m_Operators", arr(operators)),
        ("m_Children", arr(["a", "b", "c", "d"].map(|c| obj(vec![("m_ChildRef", res(c))])).to_vec())),
    ])
}

fn literal(value: f64) -> Node {
    obj(vec![("m_nType", s("PF_TYPE_LITERAL")), ("m_flLiteralValue", num(value))])
}

fn run(fields: Vec<(&str, Node)>) -> Sim {
    let child = || effect(vec![("m_nMaxParticles", int(4))]);
    let mut sim = play(&vec![("root", parent(fields, true)), ("a", child()), ("b", child()), ("c", child()), ("d", child())]);
    sim.step(STEP);
    sim
}

fn point(sim: &Sim, child: usize, i: usize) -> ControlPoint {
    sim.systems()[child + 1].points().get(i)
}

fn places(sim: &Sim, i: usize) -> [[f32; 3]; 4] {
    [0, 1, 2, 3].map(|c| point(sim, c, i).position)
}

fn at(x: f32) -> [f32; 3] {
    [x, 0.0, 1.0]
}

const NOWHERE: [f32; 3] = [0.0; 3];

fn yes() -> Node {
    Node::new(s2_kv3::WireType::True, s2_kv3::Val::None)
}

#[test]
fn each_child_gets_the_next_particle() {
    let sim = run(vec![("m_nParticleIncrement", literal(1.0)), ("m_nFirstControlPoint", int(2))]);
    assert_eq!(places(&sim, 2), [at(0.0), at(10.0), at(20.0), NOWHERE]);
    assert_eq!(places(&sim, 3), [NOWHERE; 4]);
}

#[test]
fn a_negative_step_wraps_around_once() {
    let sim = run(vec![("m_nParticleIncrement", literal(-1.0))]);
    assert_eq!(places(&sim, 0), [at(0.0), at(20.0), at(10.0), NOWHERE]);
}

#[test]
fn the_first_source_takes_from_the_number_of_children_served() {
    let sim = run(vec![("m_nParticleIncrement", literal(1.0)), ("m_nFirstSourcePoint", literal(2.0))]);
    assert_eq!(places(&sim, 0), [at(20.0), NOWHERE, NOWHERE, NOWHERE]);
}

#[test]
fn the_particle_count_can_set_the_number() {
    let sim = run(vec![("m_nParticleIncrement", literal(1.0)), ("m_nNumControlPoints", int(1)), ("m_bNumBasedOnParticleCount", yes())]);
    assert_eq!(places(&sim, 0), [at(0.0), at(10.0), at(20.0), NOWHERE]);
}

#[test]
fn an_attribute_turns_the_point_when_the_movement_does_not() {
    let sim = run(vec![("m_nOrientationField", int(0))]);
    assert_eq!(point(&sim, 0, 0).forward, [0.0, 0.0, 1.0]);
    assert_eq!(point(&sim, 0, 0).up, [-1.0, 0.0, 0.0]);
    let sim = run(vec![("m_nParticleIncrement", literal(1.0)), ("m_bSetOrientation", yes()), ("m_nOrientationField", int(0))]);
    assert_eq!(point(&sim, 1, 0).forward, [0.0, 0.0, 1.0]);
}

#[test]
fn the_particles_get_ids_even_with_no_child_to_serve() {
    let alone = effect(vec![
        ("m_nMaxParticles", int(8)),
        ("m_flConstantLifespan", num(100.0)),
        ("m_Emitters", arr(vec![burst(3.0)])),
        ("m_Operators", arr(vec![class("C_OP_SetPerChildControlPoint", vec![])])),
    ]);
    let mut sim = play(&vec![("root", alone)]);
    sim.step(STEP);
    // Ids count up from the seed.
    assert_eq!(ids(&sim), [100, 101, 102]);
}
