//! `C_INIT_RandomYawFlip` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, Sim, Tables};

const SEED: u32 = 100;

fn run(count: f64, yaw: f64, percent: Vec<(&str, Node)>) -> Sim {
    let inits = vec![init(Attribute::YAW, num(yaw)), class("C_INIT_RandomYawFlip", percent)];
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(inits))]), SEED);
    sim.step(FRAME);
    sim
}

// 151E0A: one draw per particle, in order, flipped or not; 0.5 without a stored percentage.
#[test]
fn each_particle_takes_one_draw() {
    let tables = Tables::substitute();
    let sim = run(20.0, 90.0, vec![]);
    let yaw = 90.0_f32 * 0.017453292;
    let flipped = (0..20).filter(|i| tables.random(SEED as i32 + i) < 0.5).count();
    assert!(flipped > 0 && flipped < 20);
    for i in 0..20 {
        let expected = if tables.random(SEED as i32 + i) < 0.5 { yaw + std::f32::consts::PI } else { yaw };
        assert_eq!(sim.particles().float(Attribute::YAW, i as usize), expected, "{i}");
    }
    assert_eq!(sim.random().queries(), 20);
}

#[test]
fn nothing_flips_at_zero_and_the_draws_are_still_taken() {
    let sim = run(3.0, -90.0, vec![("m_flPercent", num(0.0))]);
    assert_eq!(sim.floats(Attribute::YAW), [-90.0 * 0.017453292; 3]);
    assert_eq!(sim.random().queries(), 3);
}

#[test]
fn everything_flips_at_one() {
    let sim = run(3.0, -90.0, vec![("m_flPercent", num(1.0))]);
    let expected = (-90.0_f32 * 0.017453292) % std::f32::consts::PI + std::f32::consts::PI;
    assert_eq!(sim.floats(Attribute::YAW), [expected; 3]);
}
