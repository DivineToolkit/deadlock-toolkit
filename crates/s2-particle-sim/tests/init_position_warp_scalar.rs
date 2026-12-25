//! `C_INIT_PositionWarpScalar` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim};

/// One particle at (2, 1, 1) from point 0, warped, born in the second frame.
fn run(mut fields: Vec<(&str, Node)>) -> Sim {
    let at = nums(&[2.0, 1.0, 1.0]);
    let place = class("C_INIT_CreateWithinBox", vec![("m_vecMin", at.clone()), ("m_vecMax", at)]);
    let emitter = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(0.02))]);
    fields.extend([("m_vecWarpMin", nums(&[1.0, 1.0, 1.0])), ("m_vecWarpMax", nums(&[3.0, 5.0, 7.0]))]);
    let warp = class("C_INIT_PositionWarpScalar", fields);
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![emitter])), ("m_Initializers", arr(vec![place, warp]))]), 3);
    sim.set_point(0, ControlPoint::at([10.0, 0.0, 0.0]));
    sim.set_point(4, ControlPoint::at([2.0, 0.5, 0.0]));
    sim.step(FRAME);
    sim.step(FRAME);
    sim
}

fn places(sim: &Sim) -> [[f32; 3]; 2] {
    [Attribute::POSITION, Attribute::PREVIOUS_POSITION].map(|a| sim.particles().vector(a, 0))
}

// 147F9A: the value picks the size between the two.
#[test]
fn the_value_picks_the_size() {
    assert_eq!(places(&run(vec![("m_InputValue", num(0.5))])), [[14.0, 3.0, 4.0]; 2]);
    assert_eq!(places(&run(vec![("m_InputValue", num(0.0))])), [[12.0, 1.0, 1.0]; 2]);
}

// EA550
#[test]
fn it_has_a_radius_stored() {
    assert!(run(vec![]).particles().is_stored(Attribute::RADIUS));
}

// 1480DB: the place before has its own scale on top.
#[test]
fn the_place_before_is_scaled_on_its_own() {
    let sim = run(vec![("m_InputValue", num(0.5)), ("m_flPrevPosScale", num(0.5))]);
    assert_eq!(places(&sim), [[14.0, 3.0, 4.0], [12.0, 1.5, 2.0]]);
}

// 147EC6: a second point's position multiplies both sizes, axis by axis.
#[test]
fn a_point_can_multiply_the_sizes() {
    let sim = run(vec![("m_InputValue", num(0.5)), ("m_nScaleControlPointNumber", int(4))]);
    assert_eq!(places(&sim), [[18.0, 1.5, 0.0]; 2]);
}
