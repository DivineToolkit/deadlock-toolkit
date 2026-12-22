//! `C_INIT_InheritFromParentParticles`, `1538F0`; the numbers are also what the engine gives for a parent and child
//! linked by hand.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::{Attribute, Sim};

const STEP: f32 = 0.0625;

/// Radius, opacity and tint of its own, the same on every particle.
fn parent(count: f64) -> ParticleFile {
    let tint = obj(vec![("m_nType", s("PVEC_TYPE_LITERAL")), ("m_vLiteralValue", nums(&[0.25, 0.5, 1.0]))]);
    effect(vec![
        ("m_nMaxParticles", int(16)),
        ("m_flConstantLifespan", num(100.0)),
        ("m_Emitters", arr(vec![burst(count)])),
        (
            "m_Initializers",
            arr(vec![
                init(Attribute::RADIUS, num(4.0)),
                init(Attribute::ALPHA, num(0.75)),
                class("C_INIT_InitVec", vec![("m_nOutputField", int(6)), ("m_InputValue", tint)]),
            ]),
        ),
        ("m_Children", arr(vec![obj(vec![("m_ChildRef", res("a"))])])),
    ])
}

fn child(count: f64, fields: Vec<(&str, Node)>) -> ParticleFile {
    effect(vec![
        ("m_nMaxParticles", int(16)),
        ("m_flConstantLifespan", num(50.0)),
        ("m_Emitters", arr(vec![burst(count)])),
        ("m_Initializers", arr(vec![class("C_INIT_InheritFromParentParticles", fields)])),
    ])
}

fn run(parent_count: f64, field: Attribute, scale: f64, mut fields: Vec<(&str, Node)>) -> Sim {
    fields.push(("m_nFieldOutput", int(field.index() as i64)));
    fields.push(("m_flScale", num(scale)));
    let mut sim = play(&vec![("root", parent(parent_count)), ("a", child(5.0, fields))]);
    sim.step(STEP);
    sim
}

fn floats(sim: &Sim, a: Attribute) -> Vec<f32> {
    let p = sim.systems()[1].particles();
    (0..p.len()).map(|i| p.float(a, i)).collect()
}

fn whole(sim: &Sim, a: Attribute) -> Vec<i32> {
    let p = sim.systems()[1].particles();
    (0..p.len()).map(|i| p.int(a, i)).collect()
}

#[test]
fn numbers_are_scaled_and_only_opacity_is_held_back() {
    assert_eq!(floats(&run(2.0, Attribute::RADIUS, 2.5, vec![]), Attribute::RADIUS), [10.0; 5]);
    assert_eq!(floats(&run(2.0, Attribute::ALPHA, 2.5, vec![]), Attribute::ALPHA), [1.0; 5]);
    assert_eq!(floats(&run(2.0, Attribute::ALPHA, -1.0, vec![]), Attribute::ALPHA), [0.0; 5]);
}

#[test]
fn a_color_is_held_back_as_well() {
    let sim = run(2.0, Attribute::TINT, 2.0, vec![]);
    assert_eq!(sim.systems()[1].particles().vector(Attribute::TINT, 4), [0.5, 1.0, 1.0]);
}

#[test]
fn the_parents_particles_are_taken_in_turn() {
    let sim = run(3.0, Attribute::RADIUS, 1.0, vec![]);
    assert_eq!(whole(&sim, Attribute::PARENT_INDEX), [0, 1, 2, 0, 1]);
    let sim = run(4.0, Attribute::RADIUS, 1.0, vec![("m_nIncrement", int(3))]);
    assert_eq!(whole(&sim, Attribute::PARENT_INDEX), [0, 3, 0, 3, 0]);
}

#[test]
fn a_random_one_is_drawn_for_each() {
    let random = || vec![("m_bRandomDistribution", yes()), ("m_nRandomSeed", int(5))];
    let sim = run(4.0, Attribute::RADIUS, 1.0, random());
    let r = sim.systems()[1].random();
    let want: Vec<i32> = (0..5).map(|n| (4.0 * r.at(r.seed() + n + 5)) as i32).collect();
    assert_eq!(whole(&sim, Attribute::PARENT_INDEX), want);
    let drawn = |fields| run(4.0, Attribute::RADIUS, 1.0, fields).systems()[1].random().queries();
    assert_eq!(drawn(vec![("m_bRandomDistribution", yes())]), drawn(vec![]) + 5);
}

#[test]
fn a_parent_without_particles_changes_nothing() {
    let sim = run(0.0, Attribute::RADIUS, 2.5, vec![]);
    assert_eq!(floats(&sim, Attribute::RADIUS), [5.0; 5]);
}
