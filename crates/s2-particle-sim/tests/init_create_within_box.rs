//! `C_INIT_CreateWithinBox` in a running system.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim, Tables};

fn corners(min: [f64; 3], max: [f64; 3]) -> Vec<(&'static str, Node)> {
    vec![("m_vecMin", nums(&min)), ("m_vecMax", nums(&max)), ("m_nControlPointNumber", int(3))]
}

fn boxed(count: f64, fields: Vec<(&str, Node)>) -> s2_particle::ParticleFile {
    let initializer = class("C_INIT_CreateWithinBox", fields);
    effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(vec![initializer]))])
}

fn position(sim: &Sim, i: usize) -> [f32; 3] {
    sim.particles().vector(Attribute::POSITION, i)
}

fn near(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4), "{a:?} {b:?}");
}

// 138756: three draws a particle in the order x, y, z, from twice the seed on.
#[test]
fn three_draws_a_particle_from_twice_the_seed() {
    let mut sim = sim(&boxed(2.0, corners([0.0; 3], [1.0, 2.0, 4.0])), 5);
    sim.set_point(3, ControlPoint::at([10.0, 20.0, 30.0]));
    sim.step(FRAME);
    let table = Tables::substitute();
    for i in 0..2 {
        let r = |k| table.random(10 + 3 * i as i32 + k);
        near(position(&sim, i), [10.0 + r(0), 20.0 + 2.0 * r(1), 30.0 + 4.0 * r(2)]);
        assert_eq!(position(&sim, i), sim.particles().vector(Attribute::PREVIOUS_POSITION, i));
    }
    assert_eq!(sim.random().queries(), 6);
}

#[test]
fn local_space_turns_the_box_with_the_point() {
    let mut fields = corners([1.0, 2.0, 3.0], [1.0, 2.0, 3.0]);
    fields.push(("m_bLocalSpace", yes()));
    let mut sim = sim(&boxed(1.0, fields), 5);
    sim.set_point(3, ControlPoint { position: [10.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] });
    sim.step(FRAME);
    near(position(&sim, 0), [8.0, 1.0, 3.0]);
}

// Batches of 18 run as four groups and two single particles, numbered on; with a seed every particle is the first.
#[test]
fn evenly_spread_points_are_numbered_through_a_batch() {
    let file = |count| {
        let mut fields = corners([0.0; 3], [8.0, 9.0, 25.0]);
        fields.push(("m_randomnessParameters", obj(vec![("m_bDistributeEvenly", yes()), ("m_nSeed", int(0))])));
        boxed(count, fields)
    };
    let mut grouped = Sim::new(program(&file(18.0)), Arc::new(Tables::substitute()), s2_particle_sim::Options::unseeded(5)).unwrap();
    grouped.step(FRAME);
    near(position(&grouped, 1), [4.0, 3.0, 5.0]);
    near(position(&grouped, 6), [3.0, 2.0, 6.0]);
    // 17 is 10001 in twos, 122 in threes and 32 in fives.
    near(position(&grouped, 17), [17.0 / 32.0 * 8.0, 9.0 * (2.0 / 3.0 + 2.0 / 9.0 + 1.0 / 27.0), 25.0 * (0.4 + 3.0 / 25.0)]);
    assert_eq!(grouped.random().queries(), 0);
    let mut alone = sim(&file(3.0), 5);
    alone.step(FRAME);
    near(position(&alone, 2), [0.0; 3]);
}
