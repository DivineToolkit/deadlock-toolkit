//! `C_INIT_InitVec` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, Sim};

fn vec(value: [f64; 3], field: Attribute, more: Vec<(&'static str, Node)>) -> Node {
    let mut fields = vec![("m_InputValue", nums(&value)), ("m_nOutputField", int(field.index() as i64))];
    fields.extend(more);
    class("C_INIT_InitVec", fields)
}

fn run(count: f64, inits: Vec<Node>) -> Sim {
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(inits))]), 3);
    sim.step(FRAME);
    sim
}

fn method(name: &str) -> Vec<(&'static str, Node)> {
    vec![("m_nSetMethod", s(name))]
}

fn get(sim: &Sim, a: Attribute) -> [f32; 3] {
    sim.particles().vector(a, 0)
}

// 17385F, 17384E, 17380D: the field as it is, times, plus, or plus a step's worth.
#[test]
fn each_method() {
    let tint = Attribute::TINT;
    let after = |name: &str| {
        let first = vec([1.0, 2.0, 4.0], tint, vec![]);
        get(&run(1.0, vec![first, vec([8.0, 0.5, 2.0], tint, method(name))]), tint)
    };
    assert_eq!(after("PARTICLE_SET_REPLACE_VALUE"), [8.0, 0.5, 2.0]);
    assert_eq!(after("PARTICLE_SET_SCALE_CURRENT_VALUE"), [8.0, 1.0, 8.0]);
    assert_eq!(after("PARTICLE_SET_ADD_TO_CURRENT_VALUE"), [9.0, 2.5, 6.0]);
    assert_eq!(after("PARTICLE_SET_RAMP_CURRENT_VALUE"), [8.0 * FRAME + 1.0, 0.5 * FRAME + 2.0, 2.0 * FRAME + 4.0]);
}

#[test]
fn without_fields_the_tint_becomes_nothing() {
    let sim = run(1.0, vec![class("C_INIT_InitVec", vec![])]);
    assert_eq!(get(&sim, Attribute::TINT), [0.0; 3]);
}

// 1738DB
#[test]
fn a_unit_length_when_asked() {
    let unit = || vec![("m_bNormalizedOutput", yes())];
    let sim = run(1.0, vec![vec([0.0, 3.0, 4.0], Attribute::TINT, unit())]);
    assert_eq!(get(&sim, Attribute::TINT), [0.0, 0.6, 0.8]);
    let none = run(1.0, vec![vec([0.0; 3], Attribute::TINT, unit())]);
    assert_eq!(get(&none, Attribute::TINT), [0.0; 3]);
}

// 1736E1: where the particle was is set too, only with the position.
#[test]
fn the_previous_position_follows_when_asked() {
    let both = || vec![("m_bWritePreviousPosition", yes())];
    let sim = run(1.0, vec![vec([1.0, 2.0, 3.0], Attribute::POSITION, both())]);
    assert_eq!((get(&sim, Attribute::POSITION), get(&sim, Attribute::PREVIOUS_POSITION)), ([1.0, 2.0, 3.0], [1.0, 2.0, 3.0]));
    let other = run(1.0, vec![vec([1.0, 2.0, 3.0], Attribute::TINT, both())]);
    assert_eq!(get(&other, Attribute::PREVIOUS_POSITION), [0.0; 3]);
}
