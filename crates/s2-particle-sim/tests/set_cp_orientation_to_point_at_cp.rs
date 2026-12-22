//! `C_OP_SetCPOrientationToPointAtCP` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{ControlPoint, Sim};

/// Point 1 at (0, 10, 0) and point 0 at the origin, after one frame.
fn run(mut fields: Vec<(&str, Node)>) -> Sim {
    fields.push(("m_nInputCP", int(1)));
    let turn = class("C_OP_SetCPOrientationToPointAtCP", fields);
    let mut sim = sim(&effect(vec![("m_PreEmissionOperators", arr(vec![turn]))]), 1);
    sim.set_point(0, ControlPoint::default());
    sim.set_point(1, ControlPoint::at([0.0, 10.0, 0.0]));
    sim.step(FRAME);
    sim
}

fn forward(sim: &Sim) -> [f32; 3] {
    sim.points().get(0).forward
}

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
}

#[test]
fn the_point_looks_at_the_other() {
    close(forward(&run(vec![])), [0.0, 1.0, 0.0]);
    close(forward(&run(vec![("m_bPointAway", yes())])), [0.0, -1.0, 0.0]);
}

// 28A87E: each step goes that share of what is left; the first frame has two, one from the start.
#[test]
fn it_turns_part_of_the_way() {
    let (sin, cos) = 67.5_f32.to_radians().sin_cos();
    close(forward(&run(vec![("m_flInterpolation", num(0.5))])), [cos, sin, 0.0]);
    close(forward(&run(vec![("m_flInterpolation", num(0.0))])), [1.0, 0.0, 0.0]);
}
