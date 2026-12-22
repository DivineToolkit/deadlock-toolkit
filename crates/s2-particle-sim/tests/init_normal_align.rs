//! `C_INIT_NormalAlignToCP` in a running system.

mod common;

use common::*;
use s2_particle_sim::{Attribute, ControlPoint, Sim};

fn aligned(axis: &str, start: f64) -> Sim {
    let align = class("C_INIT_NormalAlignToCP", vec![("m_transformInput", obj(vec![("m_nControlPoint", int(2))])), ("m_nControlPointAxis", s(axis))]);
    let emitter = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(20.0)), ("m_flStartTime", num(start))]);
    sim(&effect(vec![("m_Emitters", arr(vec![emitter])), ("m_Initializers", arr(vec![align]))]), 5)
}

fn turned() -> ControlPoint {
    ControlPoint { position: [0.0; 3], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }
}

fn normal(sim: &Sim, i: usize, want: [f32; 3]) {
    let n = sim.particles().vector(Attribute::NORMAL, i);
    assert!(n.iter().zip(want).all(|(a, b)| (a - b).abs() < 2e-3), "{n:?} {want:?}");
}

#[test]
fn every_particle_takes_the_axis_of_the_control_point() {
    for (axis, want) in [("PARTICLE_CP_AXIS_X", [0.0, 1.0, 0.0]), ("PARTICLE_CP_AXIS_NEGATIVE_Y", [1.0, 0.0, 0.0])] {
        let mut sim = aligned(axis, 0.0);
        sim.set_point(2, turned());
        sim.step(FRAME);
        normal(&sim, 0, want);
        normal(&sim, 19, want);
    }
}

// The point turns a quarter during the second frame; birth at 0.02 is a fifth of the way through it.
#[test]
fn the_axis_is_the_one_at_birth() {
    let mut sim = aligned("PARTICLE_CP_AXIS_X", 0.02);
    sim.step(FRAME);
    sim.set_point(2, turned());
    sim.step(FRAME);
    let angle = std::f32::consts::FRAC_PI_2 * 0.2;
    normal(&sim, 0, [angle.cos(), angle.sin(), 0.0]);
}
