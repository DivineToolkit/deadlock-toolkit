//! `C_INIT_InitialRepulsionVelocity` over flat ground.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Options, Sim};

const CLASS: &str = "C_INIT_InitialRepulsionVelocity";

/// Three particles born at (0, 0, 6) with radius 2, and a child of group 7. Point 0 is 48 above the ground.
fn pushed(fields: Vec<(&str, Node)>) -> Sim {
    let place = class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", nums(&[0.0, 0.0, 6.0]))]);
    let root = effect(vec![
        ("m_Emitters", arr(vec![burst(3.0)])),
        ("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(9.0)), init(Attribute::RADIUS, num(2.0)), place, class(CLASS, fields)])),
        ("m_Children", arr(vec![obj(vec![("m_ChildRef", res("a"))])])),
    ]);
    let mut sim = play_with(&vec![("root", root), ("a", effect(vec![("m_nGroupID", int(7))]))], Options::unseeded(1));
    sim.set_point(0, ControlPoint::at([0.0, 0.0, 48.0]));
    sim.set_point(1, ControlPoint::at([2.0, 0.0, 0.0]));
    sim.step(0.05);
    sim
}

fn heights(sim: &Sim) -> Vec<f32> {
    (0..3).map(|i| sim.particles().vector(Attribute::POSITION, i)[2]).collect()
}

// 151560
#[test]
fn all_go_away_from_what_is_near_the_point() {
    // A line of 64 ends after 3 quarters, so a quarter is near: (4 - 0) * 0.25 + 0 times 0.25.
    let max = || ("m_vecOutputMax", nums(&[4.0, 4.0, 4.0]));
    assert_eq!(heights(&pushed(vec![max()])), [6.25; 3]);
    // Nothing within reach.
    assert_eq!(heights(&pushed(vec![max(), ("m_flTraceLength", num(40.0))])), [6.0; 3]);
    // 0.25 times the radius, times it again for the next.
    assert_eq!(heights(&pushed(vec![max(), ("m_bProportional", yes())])), [6.5, 7.0, 8.0]);
}

#[test]
fn where_a_particle_was_only_moves_with_it_when_asked() {
    let speed = |fields| {
        let sim = pushed(fields);
        let at = |a| sim.particles().vector(a, 0)[2];
        at(Attribute::POSITION) - at(Attribute::PREVIOUS_POSITION)
    };
    assert_eq!(speed(vec![("m_bTranslate", yes())]) - speed(vec![]), -0.0625);
}

#[test]
fn a_child_is_told_the_way_and_takes_it_over() {
    let sim = pushed(vec![("m_nChildCP", int(11)), ("m_nChildGroupID", int(7))]);
    let child = |k| sim.systems()[1].points().get(k).position;
    assert_eq!((child(11), child(12)), ([0.0, 0.0, 0.25], [0.25, 0.0, 0.0]));
    let other = pushed(vec![("m_nChildCP", int(11)), ("m_nChildGroupID", int(6))]);
    assert_eq!(other.systems()[1].points().get(11).position, [0.0; 3]);
    // The way is where point 0 is, how much the first number of point 1: 2 + (3 - 2) * 2.
    let taken = pushed(vec![("m_bInherit", yes()), ("m_vecOutputMin", nums(&[2.0; 3])), ("m_vecOutputMax", nums(&[3.0; 3]))]);
    assert_eq!(heights(&taken), [6.0 + 4.0 * 48.0; 3]);
}

// 1512D9
#[test]
fn each_particle_looks_along_what_the_one_before_left_of_the_sides() {
    // 1/4 of 8 stops the first: near by 0.25. The second line down is 2 up instead and meets nothing.
    let each = pushed(vec![("m_bPerParticle", yes()), ("m_flTraceLength", num(8.0))]);
    assert_eq!(heights(&each), [6.0625, 6.0, 6.0]);
    let short = pushed(vec![("m_bPerParticle", yes()), ("m_bPerParticleTR", yes())]);
    assert_eq!(heights(&short), [6.0; 3]);
}
