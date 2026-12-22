//! `C_INIT_NormalOffset` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim, Tables};

const SEED: u32 = 100;

fn system(count: f64, fields: Vec<(&str, Node)>) -> s2_particle::ParticleFile {
    effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(vec![class("C_INIT_NormalOffset", fields)]))])
}

/// Born in the second frame, when the points are where they were.
fn late(fields: Vec<(&str, Node)>) -> s2_particle::ParticleFile {
    let emitter = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(0.02))]);
    effect(vec![("m_Emitters", arr(vec![emitter])), ("m_Initializers", arr(vec![class("C_INIT_NormalOffset", fields)]))])
}

fn normal(sim: &Sim, i: usize) -> [f32; 3] {
    sim.particles().vector(Attribute::NORMAL, i)
}

// 15BE6C: three draws per particle, the seed counted twice; the normal starts as +Z.
#[test]
fn each_particle_takes_three_draws() {
    let mut sim = sim(&system(3.0, vec![("m_OffsetMin", nums(&[1.0, 2.0, 3.0])), ("m_OffsetMax", nums(&[2.0, 4.0, 7.0]))]), SEED);
    sim.step(FRAME);
    let draw = |k: i32| Tables::substitute().random(2 * SEED as i32 + k);
    for i in 0..3 {
        let q = 3 * i as i32;
        let want = [draw(q) + 1.0, 2.0 * draw(q + 1) + 2.0, 4.0 * draw(q + 2) + 3.0 + 1.0];
        assert_eq!(normal(&sim, i), want, "{i}");
    }
    assert_eq!(sim.random().queries(), 9);
}

// 15BFC5
#[test]
fn a_local_offset_turns_with_the_control_point() {
    let one = nums(&[1.0, 0.0, 0.0]);
    let fields = vec![("m_OffsetMin", one.clone()), ("m_OffsetMax", one), ("m_bLocalCoords", yes()), ("m_nControlPointNumber", int(2))];
    let mut sim = sim(&late(fields), SEED);
    sim.set_point(2, ControlPoint { position: [5.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] });
    sim.step(FRAME);
    sim.step(FRAME);
    assert_eq!(normal(&sim, 0), [0.0, 1.0, 1.0]);
}
