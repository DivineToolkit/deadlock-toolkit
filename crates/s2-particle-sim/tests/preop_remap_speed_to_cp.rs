//! `C_OP_RemapSpeedtoCP`, `279A30`; the numbers are also what the engine gives.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{ControlPoint, Sim};

const STEP: f32 = 0.0625;

/// Point 1 is followed, the x of point 2 is written.
fn run(mut fields: Vec<(&str, Node)>) -> Sim {
    fields.extend([("m_nInControlPointNumber", int(1)), ("m_flInputMin", num(0.0)), ("m_flOutputMin", num(1.0)), ("m_flOutputMax", num(5.0))]);
    if !fields.iter().any(|f| f.0 == "m_nOutControlPointNumber") {
        fields.push(("m_nOutControlPointNumber", int(2)));
    }
    if !fields.iter().any(|f| f.0 == "m_flInputMax") {
        fields.push(("m_flInputMax", num(200.0)));
    }
    let root = effect(vec![("m_PreEmissionOperators", arr(vec![class("C_OP_RemapSpeedtoCP", fields)]))]);
    let mut sim = play(&vec![("root", root)]);
    // In the first frame a point has not moved yet.
    frame(&mut sim, 0.0);
    sim
}

/// Moves point 1 to `x` and returns what point 2 reads after the frame.
fn frame(sim: &mut Sim, x: f32) -> f32 {
    let point = ControlPoint { position: [x, 0.0, 0.0], ..ControlPoint::default() };
    sim.set_point(1, point);
    sim.step(STEP);
    sim.points().get(2).position[0]
}

fn yes() -> Node {
    Node::new(s2_kv3::WireType::True, s2_kv3::Val::None)
}

#[test]
fn the_speed_of_the_point_is_remapped() {
    let mut sim = run(vec![]);
    assert_eq!(frame(&mut sim, 10.0), 4.2);
    assert_eq!(frame(&mut sim, 10.0), 1.0);
    assert_eq!(frame(&mut sim, 30.0), 5.0);
}

#[test]
fn the_change_of_velocity_is_taken_from_the_step_before() {
    let mut sim = run(vec![("m_bUseDeltaV", yes())]);
    assert_eq!(frame(&mut sim, 10.0), 4.2);
    // Stopping changes the velocity as much as starting did.
    assert_eq!(frame(&mut sim, 10.0), 4.2);
    assert_eq!(frame(&mut sim, 10.0), 1.0);
}

#[test]
fn equal_input_ends_make_a_threshold() {
    let mut sim = run(vec![("m_flInputMin", num(96.0)), ("m_flInputMax", num(96.0))]);
    assert_eq!(frame(&mut sim, 10.0), 5.0);
    assert_eq!(frame(&mut sim, 11.0), 1.0);
}

#[test]
fn the_followed_point_is_never_written() {
    let mut sim = run(vec![("m_nOutControlPointNumber", int(1))]);
    frame(&mut sim, 10.0);
    assert_eq!(sim.points().get(1).position[0], 10.0);
    assert_eq!(sim.points().get(2).position[0], 0.0);
}
