//! `C_INIT_InheritVelocity` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim};

/// Two particles born in the second frame, the point having moved since the first.
fn run(fields: Vec<(&str, Node)>, moved: f32) -> Sim {
    let emitter = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(2.0)), ("m_flStartTime", num(0.02))]);
    let inits = vec![class("C_INIT_InheritVelocity", fields)];
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![emitter])), ("m_Initializers", arr(inits))]), 1);
    sim.set_point(1, ControlPoint::at([0.0; 3]));
    sim.step(FRAME);
    sim.set_point(1, ControlPoint::at([moved, 0.0, 0.0]));
    sim.step(FRAME);
    sim
}

// 14DAE6: the place before takes the speed off, so the next move goes on with it.
#[test]
fn particles_take_the_points_move() {
    let sim = run(vec![("m_nControlPointNumber", int(1)), ("m_flVelocityScale", num(0.5))], 2.0);
    // Both steps are as long, so the move of one is the move of the next.
    let v = ((2.0 * FRAME) * (1.0 / FRAME)) * 0.5;
    for i in 0..2 {
        assert_eq!(sim.particles().vector(Attribute::PREVIOUS_POSITION, i), [-v, 0.0, 0.0]);
        assert_eq!(sim.particles().vector(Attribute::POSITION, i), [0.0; 3]);
    }
    assert_eq!(sim.random().queries(), 0);
}

#[test]
fn a_still_point_and_a_far_jump_give_nothing() {
    for moved in [0.0, 1000.0] {
        let sim = run(vec![("m_nControlPointNumber", int(1))], moved);
        assert_eq!(sim.particles().vector(Attribute::PREVIOUS_POSITION, 0), [0.0; 3]);
    }
}
