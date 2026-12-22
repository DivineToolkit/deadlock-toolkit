//! `C_INIT_CreateSequentialPathV2` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::{Attribute, ControlPoint, Sim, Tables};

fn chain(count: f64, path: Vec<(&str, Node)>, mut fields: Vec<(&str, Node)>) -> ParticleFile {
    fields.push(("m_PathParams", obj(path)));
    effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(vec![class("C_INIT_CreateSequentialPathV2", fields)]))])
}

fn played(file: &ParticleFile, points: &[[f32; 3]]) -> Sim {
    let mut sim = sim(file, 5);
    for (i, p) in points.iter().enumerate() {
        sim.set_point(i, ControlPoint::at(*p));
    }
    sim.step(FRAME);
    sim
}

fn position(sim: &Sim, i: usize) -> [f32; 3] {
    sim.particles().vector(Attribute::POSITION, i)
}

fn near(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3), "{a:?} {b:?}");
}

#[test]
fn particles_are_spread_evenly_and_turn_back() {
    let fields = vec![("m_flNumToAssign", num(5.0)), ("m_bLoop", Node::new(s2_kv3::WireType::False, s2_kv3::Val::None))];
    let sim = played(&chain(7.0, vec![("m_nEndControlPointNumber", int(1))], fields), &[[0.0; 3], [8.0, 4.0, 0.0]]);
    for (i, t) in [0.0, 0.25, 0.5, 0.75, 1.0, 0.75, 0.5].into_iter().enumerate() {
        near(position(&sim, i), [8.0 * t, 4.0 * t, 0.0]);
        near(sim.particles().vector(Attribute::PREVIOUS_POSITION, i), position(&sim, i));
    }
    assert_eq!(sim.random().queries(), 21);
}

// The curve goes through the middle point halfway.
#[test]
fn a_middle_point_bends_the_path() {
    let path = vec![("m_nMidControlPointNumber", int(1)), ("m_nEndControlPointNumber", int(2)), ("m_vEndOffset", nums(&[0.0, 0.0, 2.0]))];
    let sim = played(&chain(3.0, path, vec![("m_flNumToAssign", num(3.0))]), &[[0.0; 3], [1.0, 6.0, 0.0], [4.0, 0.0, 0.0]]);
    near(position(&sim, 1), [1.0, 6.0, 0.0]);
    near(position(&sim, 2), [4.0, 0.0, 2.0]);
    // The offset has its place even where it is not saved.
    assert!(sim.particles().is_stored(Attribute::HITBOX_RELATIVE));
    assert_eq!(sim.particles().vector(Attribute::HITBOX_RELATIVE, 1), [0.0; 3]);
}

// Two legs for points 0, 1 and 2; the offset inside the leg and its ends are saved.
#[test]
fn pairs_of_points_make_one_leg_each() {
    let fields = vec![("m_flNumToAssign", num(5.0)), ("m_bCPPairs", yes()), ("m_bSaveOffset", yes())];
    let points = [[0.0; 3], [10.0, 0.0, 0.0], [10.0, 20.0, 0.0]];
    let sim = played(&chain(5.0, vec![("m_nEndControlPointNumber", int(2))], fields), &points);
    for (i, at) in [[0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [10.0, 20.0, 0.0]].into_iter().enumerate() {
        near(position(&sim, i), at);
    }
    near(sim.particles().vector(Attribute::HITBOX_RELATIVE, 1), [0.5, 0.0, 1.0]);
    near(sim.particles().vector(Attribute::HITBOX_RELATIVE, 4), [1.0, 1.0, 2.0]);
}

// A single slot: every particle at the start, moved by 3 draws each in turn.
#[test]
fn the_distance_scatters_in_draw_order() {
    let fields = vec![("m_flNumToAssign", num(1.0)), ("m_fMaxDistance", num(2.0))];
    let sim = played(&chain(2.0, vec![("m_nEndControlPointNumber", int(1))], fields), &[[0.0; 3], [8.0, 0.0, 0.0]]);
    let table = Tables::substitute();
    for i in 0..2 {
        let q = 5 + 3 * i as i32;
        near(position(&sim, i), [0, 1, 2].map(|k| 4.0 * table.random(q + k) - 2.0));
    }
}
