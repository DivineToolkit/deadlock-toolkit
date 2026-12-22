//! `C_INIT_RemapTransformOrientationToRotations` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim};

/// Two particles after one frame, point 2 turned a quarter to the left.
fn run(mut fields: Vec<(&str, Node)>) -> Sim {
    fields.push(("m_TransformInput", obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(2))])));
    let remap = class("C_INIT_RemapTransformOrientationToRotations", fields);
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(2.0)])), ("m_Initializers", arr(vec![remap]))]), 1);
    sim.set_point(2, ControlPoint { position: [5.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] });
    sim.step(FRAME);
    sim
}

fn angles(sim: &Sim, i: usize) -> [f32; 3] {
    [Attribute::PITCH, Attribute::YAW, Attribute::ROTATION].map(|a| sim.particles().float(a, i))
}

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
}

#[test]
fn particles_take_the_orientation() {
    let quarter = std::f32::consts::FRAC_PI_2;
    for i in 0..2 {
        close(angles(&run(vec![]), i), [0.0, quarter, 0.0]);
        close(angles(&run(vec![("m_vecRotation", nums(&[0.0, 90.0, 0.0]))]), i), [0.0, 2.0 * quarter, 0.0]);
    }
}

#[test]
fn a_normal_looks_the_way_the_point_does() {
    for quat in [false, true] {
        let mut fields = vec![("m_bWriteNormal", yes())];
        if quat {
            fields.push(("m_bUseQuat", yes()));
        }
        let sim = run(fields);
        close(sim.particles().vector(Attribute::NORMAL, 1), [0.0, 1.0, 0.0]);
        close(angles(&sim, 1), [0.0; 3]);
    }
}
