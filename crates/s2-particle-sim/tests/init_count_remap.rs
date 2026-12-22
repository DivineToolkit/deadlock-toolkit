//! `C_INIT_RemapParticleCountToScalar` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint};

fn remap(mut fields: Vec<(&str, Node)>) -> Node {
    fields.push(("m_flOutputMin", num(0.0)));
    fields.push(("m_flOutputMax", num(100.0)));
    class("C_INIT_RemapParticleCountToScalar", fields)
}

fn radii(count: f64, per_frame: i64, frames: usize, fields: Vec<(&str, Node)>) -> Vec<f32> {
    let emitter = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(count)), ("m_nMaxEmittedPerFrame", int(per_frame))]);
    let file = effect(vec![("m_Emitters", arr(vec![emitter])), ("m_Initializers", arr(vec![remap(fields)]))]);
    let mut sim = sim(&file, 5);
    sim.set_point(1, ControlPoint::at([0.0, 0.0, 2.0]));
    for _ in 0..frames {
        sim.step(FRAME);
    }
    sim.floats(Attribute::RADIUS)
}

#[test]
fn the_count_goes_on_from_step_to_step() {
    let range = || vec![("m_nInputMax", int(4))];
    assert_eq!(radii(6.0, 6, 1, range()), [0.0, 25.0, 50.0, 75.0, 100.0, 100.0]);
    assert_eq!(radii(6.0, 2, 3, range()), [0.0, 25.0, 50.0, 75.0, 100.0, 100.0]);
}

#[test]
fn a_wrapping_count_starts_over_after_the_end() {
    let fields = vec![("m_nInputMax", int(2)), ("m_bWrap", yes())];
    assert_eq!(radii(7.0, 7, 1, fields), [0.0, 50.0, 100.0, 0.0, 50.0, 100.0, 0.0]);
}

#[test]
fn outside_an_active_range_nothing_is_set() {
    // The constant radius is 5.
    let fields = vec![("m_nInputMin", int(1)), ("m_nInputMax", int(3)), ("m_bActiveRange", yes()), ("m_nSetMethod", s("PARTICLE_SET_ADD_TO_CURRENT_VALUE"))];
    assert_eq!(radii(5.0, 1, 5, fields), [5.0, 5.0, 55.0, 105.0, 5.0]);
}

#[test]
fn a_control_point_scales_the_range_and_an_empty_one_is_a_step() {
    let scaled = vec![("m_nInputMax", int(2)), ("m_nScaleControlPoint", int(1)), ("m_nScaleControlPointField", int(2))];
    assert_eq!(radii(5.0, 5, 1, scaled), [0.0, 25.0, 50.0, 75.0, 100.0]);
    let none = vec![("m_nInputMax", int(2)), ("m_nScaleControlPoint", int(1))];
    // The x of the point is 0: every count is at or past an end of 0.
    assert_eq!(radii(2.0, 2, 1, none), [100.0, 100.0]);
}
