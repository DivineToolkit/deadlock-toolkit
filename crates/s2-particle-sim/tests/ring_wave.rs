//! `C_INIT_RingWave` in a running system.

mod common;

use common::*;
use s2_kv3::{Node, Val, WireType};
use s2_particle_sim::{Attribute, ControlPoint, Sim, Tables};

const SEED: u32 = 100;

fn run(emitters: Vec<Node>, fields: Vec<(&str, Node)>, frames: usize) -> Sim {
    let file = effect(vec![("m_Emitters", arr(emitters)), ("m_Initializers", arr(vec![class("C_INIT_RingWave", fields)]))]);
    let mut sim = sim(&file, SEED);
    for _ in 0..frames {
        sim.step(FRAME);
    }
    sim
}

/// What counts as the step before the first one.
const FIRST: f32 = 0.05;

fn no() -> Node {
    Node::new(WireType::False, Val::None)
}

fn literal(v: f64) -> Node {
    obj(vec![("m_nType", s("PF_TYPE_LITERAL")), ("m_flLiteralValue", num(v))])
}

fn ring(radius: f64, fields: Vec<(&'static str, Node)>) -> Vec<(&'static str, Node)> {
    let mut all = vec![("m_flInitialRadius", literal(radius)), ("m_bEvenDistribution", yes())];
    all.extend(fields);
    all
}

fn at(sim: &Sim, i: usize) -> [f32; 3] {
    sim.particles().vector(Attribute::POSITION, i)
}

fn before(sim: &Sim, i: usize) -> [f32; 3] {
    sim.particles().vector(Attribute::PREVIOUS_POSITION, i)
}

fn near(a: [f32; 3], b: [f32; 3]) {
    assert!((0..3).all(|k| (a[k] - b[k]).abs() < 1e-4), "{a:?} is not {b:?}");
}

// 126095: with no count of its own the ring is shared by the particles there are, the first one a step along.
#[test]
fn an_even_ring_counts_on_from_one() {
    let sim = run(vec![burst(4.0)], ring(10.0, vec![]), 1);
    for (i, p) in [[0.0, 10.0, 0.0], [-10.0, 0.0, 0.0], [0.0, -10.0, 0.0], [10.0, 0.0, 0.0]].into_iter().enumerate() {
        near(at(&sim, i), p);
        near(before(&sim, i), p);
    }
    // Three draws for the jitter and one for the speed, whether or not they can matter.
    assert_eq!(sim.random().queries(), 16);
}

#[test]
fn the_count_round_the_ring_is_kept_between_batches() {
    let later = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(0.02))]);
    let sim = run(vec![burst(1.0), later], ring(10.0, vec![("m_flParticlesPerOrbit", literal(4.0))]), 2);
    near(at(&sim, 1), [-10.0, 0.0, 0.0]);
}

// 12644A: a fourth draw, times the particle's number.
// Slot 21 does nothing.
#[test]
fn a_restart_goes_on_round_the_ring() {
    let mut fields = ring(10.0, vec![]);
    fields.push(("m_flParticlesPerOrbit", literal(4.0)));
    let mut sim = run(vec![burst(1.0)], fields, 1);
    near(at(&sim, 0), [0.0, 10.0, 0.0]);
    sim.restart();
    sim.step(FRAME);
    near(at(&sim, 0), [-10.0, 0.0, 0.0]);
}

// 126600
#[test]
fn long_axes_widen_the_ring() {
    let file = effect(vec![("m_Emitters", arr(vec![burst(4.0)])), ("m_Initializers", arr(vec![class("C_INIT_RingWave", ring(10.0, vec![]))]))]);
    let mut sim = sim(&file, SEED);
    let long = ControlPoint { up: [0.0, 0.0, 3.0], ..ControlPoint::at([1.0, 0.0, 0.0]) };
    assert!(sim.set_point(0, long));
    sim.step(FRAME);
    near(at(&sim, 0), [1.0, 30.0, 0.0]);
}

#[test]
fn an_uneven_ring_draws_each_step() {
    let sim = run(vec![burst(2.0)], vec![("m_flInitialRadius", literal(10.0))], 1);
    for i in 0..2 {
        let draw = Tables::substitute().random(SEED as i32 + 5 * i as i32 + 3);
        let (sin, cos) = ((i + 1) as f32 * (draw * 6.2831855)).sin_cos();
        near(at(&sim, i), [10.0 * cos, 10.0 * sin, 0.0]);
    }
    assert_eq!(sim.random().queries(), 10);
}

#[test]
fn speed_throws_away_from_the_centre() {
    let fields = ring(10.0, vec![("m_flInitialSpeedMin", literal(100.0)), ("m_flInitialSpeedMax", literal(100.0))]);
    let sim = run(vec![burst(4.0)], fields, 1);
    let step = 100.0 * FIRST;
    near(before(&sim, 0), [0.0, 10.0 - step, 0.0]);
}

// 1266BC: a ring rolled up on end keeps its height still unless the whole velocity is wanted.
#[test]
fn only_the_flat_part_of_the_velocity_counts() {
    let fields = |flat: bool| {
        let mut f = ring(10.0, vec![("m_flRoll", literal(90.0)), ("m_bXYVelocityOnly", if flat { yes() } else { no() })]);
        f.extend([("m_flInitialSpeedMin", literal(100.0)), ("m_flInitialSpeedMax", literal(100.0))]);
        f
    };
    for flat in [true, false] {
        let sim = run(vec![burst(4.0)], fields(flat), 1);
        let step = 100.0 * FIRST;
        near(at(&sim, 0), [0.0, 0.0, 10.0]);
        near(before(&sim, 0), [0.0, 0.0, if flat { 10.0 } else { 10.0 - step }]);
    }
}

// The jitter is added after the turn, so it is not turned with the ring.
#[test]
fn thickness_is_not_turned_with_the_ring() {
    let thick = |roll: f64| run(vec![burst(1.0)], ring(0.0, vec![("m_flThickness", literal(3.0)), ("m_flRoll", literal(roll))]), 1);
    let [a, b] = [thick(0.0), thick(90.0)].map(|sim| at(&sim, 0));
    assert_eq!(a, b);
    assert!(a != [0.0; 3] && a.iter().map(|v| v * v).sum::<f32>() <= 9.0);
}

#[test]
fn no_particles_draw_nothing() {
    let sim = run(vec![burst(0.0)], ring(10.0, vec![]), 1);
    assert_eq!(sim.random().queries(), 0);
}
