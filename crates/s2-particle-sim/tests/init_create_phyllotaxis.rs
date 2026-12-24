//! `C_INIT_CreatePhyllotaxis`, `128D30`.

mod common;

use common::*;
use s2_particle_sim::{Attribute, Sim};

fn places(sim: &Sim) -> Vec<([f32; 3], f32)> {
    let p = sim.particles();
    (0..p.len()).map(|i| (p.vector(Attribute::POSITION, i), p.float(Attribute::RADIUS, i))).collect()
}

fn close(got: &[([f32; 3], f32)], expected: &[([f32; 3], f32)]) {
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    assert_eq!(got.len(), expected.len());
    assert!(got.iter().zip(expected).all(|(a, b)| a.0.iter().zip(b.0).all(|(x, y)| near(*x, y)) && near(a.1, b.1)), "{got:?}");
}

// The places are the engine's own: after a restart the spiral goes on where it stopped.
#[test]
fn the_count_goes_on_over_a_restart() {
    let spiral = class(
        "C_INIT_CreatePhyllotaxis",
        vec![
            ("m_fRadPerPoint", num(1.0)),
            ("m_fRadPerPointTo", num(-1.0)),
            ("m_fpointAngle", num(90.0)),
            ("m_fsizeOverall", num(12.0)),
            ("m_fRadBias", num(0.5)),
            ("m_fMinRad", num(1.0)),
            ("m_fDistBias", num(0.5)),
            ("m_fRadCentCore", num(2.0)),
        ],
    );
    let e = effect(vec![
        ("m_nMaxParticles", int(16)),
        ("m_flConstantLifespan", num(100.0)),
        ("m_Emitters", arr(vec![burst(3.0)])),
        ("m_Initializers", arr(vec![spiral])),
    ]);
    let mut sim = unseeded(&e, 7);
    sim.step(0.0625);
    close(&places(&sim), &[([2.0, 0.0, 0.0], 5.0), ([0.0, 8.928_204, 0.0], 8.963_327), ([-11.797_959, 0.0, 0.0], 10.604_992)]);
    sim.restart();
    sim.step(0.0625);
    close(&places(&sim), &[([0.0, -10.485_281, 0.0], 11.864_683), ([11.797_959, 0.0, 0.0], 12.926_655), ([0.0, 12.954_452, 0.0], 13.862_268)]);
}
