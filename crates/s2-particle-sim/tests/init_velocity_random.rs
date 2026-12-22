//! `C_INIT_VelocityRandom` in a running system.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::{Attribute, ControlPoint, Options, Sim, Tables};

fn moving(count: f64, fields: Vec<(&str, Node)>) -> ParticleFile {
    effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(vec![class("C_INIT_VelocityRandom", fields)]))])
}

fn previous(sim: &Sim, i: usize) -> [f32; 3] {
    sim.particles().vector(Attribute::PREVIOUS_POSITION, i)
}

fn near(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4), "{a:?} {b:?}");
}

fn corners(min: [f64; 3], max: [f64; 3]) -> Vec<(&'static str, Node)> {
    vec![("m_LocalCoordinateSystemSpeedMin", nums(&min)), ("m_LocalCoordinateSystemSpeedMax", nums(&max)), ("m_nControlPointNumber", int(2))]
}

// The first step is taken for 0.05 seconds; the old place lies that far back.
#[test]
fn a_local_speed_follows_the_axes_and_the_step_before() {
    let play = |fields| {
        let mut sim = sim(&moving(1.0, fields), 5);
        sim.set_point(2, ControlPoint { position: [9.0; 3], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] });
        sim.step(FRAME);
        previous(&sim, 0)
    };
    let fixed = || corners([10.0, 20.0, 30.0], [10.0, 20.0, 30.0]);
    near(play(fixed()), [1.0, -0.5, -1.5]);
    let mut whole = fixed();
    whole.push(("m_bIgnoreDT", yes()));
    near(play(whole), [20.0, -10.0, -30.0]);
}

// 3 draws for the corners from twice the seed on, then 3 for a direction and 1 for its speed.
#[test]
fn the_draws_of_both_speeds() {
    let mut fields = corners([0.0; 3], [1.0, 1.0, 1.0]);
    fields.push(("m_bIgnoreDT", yes()));
    let mut local = sim(&moving(1.0, fields), 5);
    local.step(FRAME);
    let table = Tables::substitute();
    near(previous(&local, 0), [-table.random(10), -table.random(11), -table.random(12)]);
    assert_eq!(local.random().queries(), 3);
    let outward = vec![("m_fSpeedMin", num(8.0)), ("m_fSpeedMax", num(8.0)), ("m_bIgnoreDT", yes())];
    let mut out = sim(&moving(3.0, outward), 5);
    out.step(FRAME);
    assert_eq!(out.random().queries(), 12);
    for i in 0..3 {
        let length = previous(&out, i).iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((length - 8.0).abs() < 1e-3, "{length}");
    }
    let mut still = sim(&moving(3.0, vec![]), 5);
    still.step(FRAME);
    assert_eq!(still.random().queries(), 0);
}

#[test]
fn evenly_spread_speeds_are_numbered_through_a_batch() {
    let mut fields = corners([0.0; 3], [8.0, 9.0, 25.0]);
    fields.push(("m_bIgnoreDT", yes()));
    fields.push(("m_randomnessParameters", obj(vec![("m_bDistributeEvenly", yes()), ("m_nSeed", int(0))])));
    let mut sim = Sim::new(program(&moving(18.0, fields)), Arc::new(Tables::substitute()), Options::unseeded(5)).unwrap();
    sim.step(FRAME);
    near(previous(&sim, 6), [-3.0, -2.0, -6.0]);
    near(previous(&sim, 17), [-17.0 / 32.0 * 8.0, -9.0 * (2.0 / 3.0 + 2.0 / 9.0 + 1.0 / 27.0), -25.0 * (0.4 + 3.0 / 25.0)]);
}
