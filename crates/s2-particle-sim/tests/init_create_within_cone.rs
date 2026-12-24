//! `C_INIT_CreateWithinCone`, `1371C0` and its group entry `136750`.

mod common;

use common::*;
use s2_particle_sim::{Attribute, ControlPoint};

/// The point moves 64 along x and turns half a radian in the second frame.
fn point(frame: u8) -> ControlPoint {
    let (sin, cos) = (0.5 * f32::from(frame)).sin_cos();
    ControlPoint { position: [64.0 * f32::from(frame), 0.0, 0.0], forward: [cos, sin, 0.0], left: [-sin, cos, 0.0], up: [0.0, 0.0, 1.0] }
}

// The places are the engine's own. A cone with no angle leaves them to the transform alone.
#[test]
fn groups_of_four_take_the_transform_between_the_frames_at_their_births() {
    let cone =
        class("C_INIT_CreateWithinCone", vec![("m_flInnerAngle", num(0.0)), ("m_flOuterAngle", num(0.0)), ("m_flSpeed", num(16.0)), ("m_flOffset", num(10.0))]);
    let e = effect(vec![
        ("m_nMaxParticles", int(64)),
        ("m_flConstantLifespan", num(100.0)),
        ("m_Emitters", arr(vec![class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(640.0))])])),
        ("m_Initializers", arr(vec![cone])),
    ]);
    let mut sim = unseeded(&e, 7);
    for frame in 0..2 {
        sim.set_point(0, point(frame));
        sim.step(0.03125);
    }
    assert_eq!(sim.count(), 40);
    let engine = [
        (0, [10.0, 0.0, 0.0], [9.2, 0.0, 0.0]),
        (20, [13.138_788, 0.239_712_57, 0.0], [12.638_933, 0.227_656_63, 0.0]),
        (23, [22.555_153, 0.958_850_26, 0.0], [22.057_55, 0.909_940_2, 0.0]),
        (24, [25.693_941, 1.198_562_9, 0.0], [25.197_72, 1.137_21, 0.0]),
        (39, [72.775_764, 4.794_251_4, 0.0], [72.336_975, 4.554_538_7, 0.0]),
    ];
    for (i, position, previous) in engine {
        for (attribute, expected) in [(Attribute::POSITION, position), (Attribute::PREVIOUS_POSITION, previous)] {
            let got = sim.particles().vector(attribute, i);
            assert!(got.iter().zip(expected).all(|(a, b): (&f32, f32)| (a - b).abs() < 1e-4), "{i}: {got:?} {expected:?}");
        }
    }
}
