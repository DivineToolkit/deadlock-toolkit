//! `C_INIT_InitialVelocityNoise` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::{noise, Attribute, ControlPoint, Sim};

const AT: [f32; 3] = [0.3, 0.6, 0.9];

fn system(count: f64, fields: Vec<(&str, Node)>) -> ParticleFile {
    let mut all = vec![
        ("m_vecOffsetLoc", nums(&AT.map(f64::from))),
        ("m_flNoiseScale", num(0.0)),
        ("m_flNoiseScaleLoc", num(1.0)),
        ("m_vecOutputMin", nums(&[-10.0, -10.0, -10.0])),
        ("m_vecOutputMax", nums(&[10.0, 10.0, 10.0])),
        ("m_bIgnoreDt", yes()),
    ];
    for (name, value) in fields {
        all.retain(|(n, _)| *n != name);
        all.push((name, value));
    }
    effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(vec![class("C_INIT_InitialVelocityNoise", all)]))])
}

/// One particle at a time, as with an explicit seed.
fn one_by_one(count: f64, fields: Vec<(&str, Node)>) -> Sim {
    let mut sim = sim(&system(count, fields), 7);
    sim.step(FRAME);
    sim
}

/// In groups of four, which takes 16 particles and no explicit seed.
fn in_groups(fields: Vec<(&str, Node)>) -> Sim {
    let mut sim = unseeded(&system(16.0, fields), 7);
    sim.step(FRAME);
    sim
}

/// What the particle was moved back by.
fn velocity(sim: &Sim, i: usize) -> [f32; 3] {
    sim.particles().vector(Attribute::PREVIOUS_POSITION, i).map(|v| -v)
}

fn values(p: [f32; 3]) -> [f32; 3] {
    let apart = [[0.0; 3], [100_000.5, 300_000.25, 9_000_001.0], [110_000.25, 310_000.75, 9_100_000.0]];
    apart.map(|a: [f32; 3]| noise::value(std::array::from_fn(|k| p[k] + a[k])))
}

fn near(a: [f32; 3], b: [f32; 3]) {
    assert!((0..3).all(|k| (a[k] - b[k]).abs() < 1e-4), "{a:?} is not {b:?}");
}

#[test]
fn noise_without_abs_spans_the_range() {
    let n = values(AT);
    near(velocity(&one_by_one(1.0, vec![]), 0), n.map(|n| n * 10.0));
    near(velocity(&in_groups(vec![]), 15), n.map(|n| n * 10.0));
}

// 1408F3: an axis without sign runs from the low end to the high one.
#[test]
fn an_axis_without_sign_takes_the_whole_range() {
    let n = values(AT);
    let sim = one_by_one(1.0, vec![("m_vecAbsVal", nums(&[1.0, 0.0, 0.0]))]);
    near(velocity(&sim, 0), [n[0].abs() * 20.0 - 10.0, n[1] * 10.0, n[2] * 10.0]);
}

// 1408FC and 13FA85: the two forms invert differently.
#[test]
fn inverting_differs_between_the_forms() {
    let n = values(AT);
    let fields = || vec![("m_vecAbsValInv", nums(&[1.0, 0.0, 0.0]))];
    near(velocity(&one_by_one(1.0, fields()), 0), [(n[0] + 1.0) * 10.0, -n[1] * 10.0, -n[2] * 10.0]);
    near(velocity(&in_groups(fields()), 0), [(1.0 - n[0]) * 10.0, n[1] * 10.0, n[2] * 10.0]);
}

#[test]
fn the_birth_time_and_offset_move_through_the_noise() {
    let sim = one_by_one(1.0, vec![("m_flNoiseScale", num(2.0)), ("m_flNoiseScaleLoc", num(0.0)), ("m_flOffset", num(0.2))]);
    let t = (0.2 + sim.particles().float(Attribute::CREATION_TIME, 0)) * 2.0;
    near(velocity(&sim, 0), values([t; 3]).map(|n| n * 10.0));
}

#[test]
fn the_velocity_counts_in_the_last_step() {
    let sim = one_by_one(1.0, vec![("m_bIgnoreDt", s2_kv3::Node::new(s2_kv3::WireType::False, s2_kv3::Val::None))]);
    // No step came before the first; it counts as 0.05 s.
    near(velocity(&sim, 0), values(AT).map(|n| n * 10.0 * 0.05));
}

// 14092C: the velocity turns with the transform, in both forms.
#[test]
fn a_set_transform_turns_the_velocity() {
    let n = values(AT).map(|n| n * 10.0);
    let fields = || vec![("m_TransformInput", obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(0))]))];
    for (count, mut sim) in [(1.0, sim(&system(1.0, fields()), 7)), (16.0, unseeded(&system(16.0, fields()), 7))] {
        sim.set_point(0, ControlPoint { position: [5.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] });
        sim.step(FRAME);
        assert_eq!(sim.particles().len() as f64, count);
        near(velocity(&sim, 0), [-n[1], n[0], n[2]]);
    }
}

#[test]
fn no_particles_are_left_alone() {
    assert_eq!(one_by_one(0.0, vec![]).particles().len(), 0);
}
