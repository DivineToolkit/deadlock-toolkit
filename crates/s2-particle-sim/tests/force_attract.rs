//! `C_OP_AttractToControlPoint` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim};

/// One particle at the origin, pulled towards point 1 at (10, 0, 0) for two frames.
fn run(fields: Vec<(&str, Node)>) -> Sim {
    let mut fields = fields;
    fields.push(("m_TransformInput", obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(1))])));
    let force = class("C_OP_AttractToControlPoint", fields);
    let movement = class("C_OP_BasicMovement", vec![]);
    let system = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Operators", arr(vec![movement])), ("m_ForceGenerators", arr(vec![force]))]);
    let mut sim = sim(&system, 1);
    sim.set_point(1, ControlPoint::at([10.0, 0.0, 0.0]));
    sim.step(FRAME);
    sim.step(FRAME);
    sim
}

fn x(sim: &Sim) -> [f32; 3] {
    sim.particles().vector(Attribute::POSITION, 0)
}

#[test]
fn a_particle_moves_towards_the_point() {
    let near = x(&run(vec![("m_fFalloffPower", num(0.0))]));
    assert!(near[0] > 0.0 && near[1] == 0.0 && near[2] == 0.0, "{near:?}");
    // Twice the amount goes twice as far, and no amount goes nowhere.
    let far = x(&run(vec![("m_fFalloffPower", num(0.0)), ("m_fForceAmount", num(200.0))]));
    assert!((far[0] - 2.0 * near[0]).abs() < 1e-6, "{near:?} {far:?}");
    assert_eq!(x(&run(vec![("m_fForceAmount", num(0.0))])), [0.0; 3]);
}

// 111DEC
#[test]
fn the_least_force_holds_when_it_is_asked_for() {
    let fields = |apply: bool| {
        let mut f = vec![("m_fForceAmount", num(0.0)), ("m_fForceAmountMin", num(100.0)), ("m_fFalloffPower", num(0.0))];
        if apply {
            f.push(("m_bApplyMinForce", yes()));
        }
        f
    };
    assert_eq!(x(&run(fields(false))), [0.0; 3]);
    assert_eq!(x(&run(fields(true))), x(&run(vec![("m_fFalloffPower", num(0.0))])));
}

// Slot 30 names the position, so it is stored without a movement.
#[test]
fn the_force_alone_stores_the_position() {
    let sim = sim(&effect(vec![("m_ForceGenerators", arr(vec![class("C_OP_AttractToControlPoint", vec![])]))]), 1);
    assert!(sim.particles().is_stored(Attribute::POSITION));
}
