//! `C_OP_InheritFromParentParticlesV2`, `1F74F0`; the numbers are also what the engine gives for a parent and child
//! linked by hand.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::{Attribute, Sim};

const STEP: f32 = 0.0625;

fn number_times(factor: f64) -> Node {
    obj(vec![("m_nType", s("PF_TYPE_PARTICLE_NUMBER")), ("m_nMapType", s("PF_MAP_TYPE_MULT")), ("m_flMultFactor", num(factor))])
}

/// Radius 0, 5, 10, lasting `life`.
fn parent(count: f64, life: Node) -> ParticleFile {
    effect(vec![
        ("m_nMaxParticles", int(16)),
        ("m_Emitters", arr(vec![burst(count)])),
        ("m_Initializers", arr(vec![init(Attribute::RADIUS, number_times(5.0)), init(Attribute::LIFETIME, life)])),
        ("m_Operators", arr(vec![decay()])),
        ("m_Children", arr(vec![obj(vec![("m_ChildRef", res("a"))])])),
    ])
}

fn child(count: f64, mut fields: Vec<(&str, Node)>) -> ParticleFile {
    fields.push(("m_nFieldOutput", int(Attribute::RADIUS.index() as i64)));
    effect(vec![
        ("m_nMaxParticles", int(16)),
        ("m_flConstantLifespan", num(50.0)),
        ("m_Emitters", arr(vec![burst(count)])),
        ("m_Operators", arr(vec![class("C_OP_InheritFromParentParticlesV2", fields)])),
    ])
}

fn run(parent_count: f64, count: f64, fields: Vec<(&str, Node)>) -> Sim {
    let mut sim = play(&vec![("root", parent(parent_count, num(100.0))), ("a", child(count, fields))]);
    sim.step(STEP);
    sim
}

fn radii(sim: &Sim) -> Vec<f32> {
    let p = sim.systems()[1].particles();
    (0..p.len()).map(|i| p.float(Attribute::RADIUS, i)).collect()
}

fn yes() -> Node {
    Node::new(s2_kv3::WireType::True, s2_kv3::Val::None)
}

#[test]
fn the_parents_values_are_taken_in_turn() {
    assert_eq!(radii(&run(3.0, 5.0, vec![])), [0.0, 5.0, 10.0, 0.0, 5.0]);
    assert_eq!(radii(&run(3.0, 5.0, vec![("m_bReverse", yes())])), [10.0, 5.0, 0.0, 10.0, 5.0]);
}

#[test]
fn the_value_is_scaled_and_then_approached() {
    let sim = run(3.0, 3.0, vec![("m_flScale", num(2.0)), ("m_flInterpolation", num(0.25))]);
    assert_eq!(radii(&sim), [3.75, 6.25, 8.75]);
}

#[test]
fn a_part_of_a_step_lies_between_two_parent_particles() {
    let sim = run(3.0, 5.0, vec![("m_bSubSample", yes()), ("m_nIncrement", num(0.5))]);
    assert_eq!(radii(&sim), [0.0, 2.5, 5.0, 7.5, 10.0]);
}

#[test]
fn a_parent_without_particles_only_kills_when_told_to() {
    let kill = vec![("m_nMissingParentBehavior", s("MISSING_PARENT_KILL"))];
    assert!(radii(&run(0.0, 3.0, kill)).is_empty());
    assert_eq!(radii(&run(0.0, 3.0, vec![])), [5.0; 3]);
}

/// The parent's first particle dies before the others.
fn after_the_first_died(behavior: &str, mut fields: Vec<(&str, Node)>) -> Vec<f32> {
    let life = obj(vec![
        ("m_nType", s("PF_TYPE_PARTICLE_NUMBER")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_flInput0", num(0.0)),
        ("m_flInput1", num(1.0)),
        ("m_flOutput0", num(0.1)),
        ("m_flOutput1", num(10.0)),
    ]);
    fields.push(("m_nMissingParentBehavior", s(behavior)));
    let mut sim = play(&vec![("root", parent(3.0, life)), ("a", child(3.0, fields))]);
    for _ in 0..4 {
        sim.step(STEP);
    }
    assert_eq!(sim.count(), 2);
    radii(&sim)
}

#[test]
fn a_gone_parent_particle_is_handled_as_told() {
    assert_eq!(after_the_first_died("MISSING_PARENT_DO_NOTHING", vec![]), [0.0, 5.0, 10.0]);
    assert_eq!(after_the_first_died("MISSING_PARENT_KILL", vec![]), [10.0, 5.0]);
    assert_eq!(after_the_first_died("MISSING_PARENT_SAME_INDEX", vec![]), [10.0, 5.0, 10.0]);
}

#[test]
fn a_particle_that_takes_nothing_does_not_use_up_a_scale() {
    // The scales are 0, 1 and 2; the first particle keeps what it had.
    assert_eq!(after_the_first_died("MISSING_PARENT_DO_NOTHING", vec![("m_flScale", number_times(1.0))]), [0.0, 0.0, 10.0]);
}
