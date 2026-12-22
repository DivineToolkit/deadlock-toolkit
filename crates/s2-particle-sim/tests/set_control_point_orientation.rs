//! `C_OP_SetControlPointOrientation` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::math::{from_angles, to_axes, Vec3};
use s2_particle_sim::{ControlPoint, Sim};

fn turning(fields: Vec<(&str, Node)>) -> Sim {
    sim(&effect(vec![("m_PreEmissionOperators", arr(vec![class("C_OP_SetControlPointOrientation", fields)]))]), 1)
}

/// Turned a quarter to the left.
fn left() -> ControlPoint {
    ControlPoint { position: [5.0, 6.0, 7.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }
}

fn is(p: ControlPoint, forward: Vec3, left: Vec3, up: Vec3) {
    let close = |a: Vec3, b: Vec3| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
    assert!(close(p.forward, forward) && close(p.left, left) && close(p.up, up), "{p:?}");
}

fn world() -> (&'static str, Node) {
    ("m_bUseWorldLocation", yes())
}

fn angles(a: [f64; 3]) -> (&'static str, Node) {
    ("m_vecRotation", nums(&a))
}

// Pitch 90 looks straight down, yaw 90 to the left, roll 90 lays the left side up.
#[test]
fn world_angles_are_pitch_yaw_and_roll() {
    let turned = |a| {
        let mut sim = turning(vec![world(), angles(a), ("m_nHeadLocation", int(4))]);
        sim.set_point(4, left());
        sim.set_point(1, ControlPoint::at([1.0, 2.0, 3.0]));
        sim.step(0.0);
        assert_eq!(sim.points().get(1).position, [1.0, 2.0, 3.0]);
        sim.points().get(1)
    };
    is(turned([90.0, 0.0, 0.0]), [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]);
    is(turned([0.0, 90.0, 0.0]), [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    is(turned([0.0, 0.0, 90.0]), [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]);
}

// Looking left and then down, seen from the point that is the head.
#[test]
fn local_angles_turn_from_the_head() {
    let turned = |fields: Vec<(&str, Node)>| {
        let mut sim = turning(fields);
        sim.set_point(4, left());
        sim.step(0.0);
        sim.points().get(1)
    };
    let head = || ("m_nHeadLocation", int(4));
    is(turned(vec![head(), angles([90.0, 0.0, 0.0])]), [0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    is(turned(vec![head(), angles([0.0, 90.0, 0.0])]), [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]);
    // No angles: the head's own axes, at the point's place.
    let copy = turned(vec![head()]);
    is(copy, [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    assert_eq!(copy.position, [0.0; 3]);
}

// 285826
#[test]
fn relative_to_itself_nothing_turns() {
    let mut sim = turning(vec![angles([0.0, 90.0, 0.0]), ("m_nHeadLocation", int(1))]);
    sim.set_point(1, left());
    sim.step(0.05);
    assert_eq!(sim.points().get(1), left());
}

// Half of a quarter turn at the start and half of what is left in the step: 45 and 67.5 degrees.
#[test]
fn an_interpolation_goes_part_of_the_way_each_time() {
    let mut sim = turning(vec![world(), angles([0.0, 90.0, 0.0]), ("m_flInterpolation", num(0.5))]);
    for degrees in [45.0_f32, 67.5] {
        sim.step(if degrees == 45.0 { 0.0 } else { 0.05 });
        let (sin, cos) = degrees.to_radians().sin_cos();
        let f = sim.points().get(1).forward;
        // The blend is a polynomial, not the exact arc.
        assert!((f[0] - cos).abs() < 1e-3 && (f[1] - sin).abs() < 1e-3, "{degrees}: {f:?}");
    }
    // Set once goes all the way, and then stays.
    let mut sim = turning(vec![world(), angles([0.0, 90.0, 0.0]), ("m_flInterpolation", num(0.5)), ("m_bSetOnce", yes())]);
    sim.step(0.0);
    is(sim.points().get(1), [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    sim.set_point(1, ControlPoint::default());
    sim.step(0.05);
    assert_eq!(sim.points().get(1), ControlPoint::default());
    sim.restart();
    sim.step(0.0);
    is(sim.points().get(1), [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
}

// 284FB0: x, y and z each take the next number, after the function's own random integers.
#[test]
fn random_angles_are_drawn_once_for_the_life_of_the_effect() {
    let fields = vec![
        world(),
        angles([0.0, 10.0, -20.0]),
        ("m_vecRotationB", nums(&[40.0, 100.0, 20.0])),
        ("m_bRandomize", yes()),
        ("m_flOpStrength", uniform(1.0, 2.0)),
    ];
    let mut sim = turning(fields);
    let r = |i: i32| sim.random().at(1 + i);
    let [forward, left, up] = to_axes(from_angles([40.0 * r(1), 90.0 * r(2) + 10.0, 40.0 * r(3) - 20.0]));
    let want = ControlPoint { position: [0.0; 3], forward, left, up };
    assert_eq!(sim.random().queries(), 4);
    for _ in 0..3 {
        sim.step(0.05);
        assert_eq!(sim.points().get(1), want);
    }
    sim.restart();
    sim.step(0.05);
    // Only the strength's integer is drawn anew.
    assert_eq!((sim.points().get(1), sim.random().queries()), (want, 5));
}

// 285120
#[test]
fn control_points_past_the_ends_are_the_last_and_the_first() {
    let mut sim = turning(vec![("m_nCP", int(99)), ("m_nHeadLocation", int(-5))]);
    sim.set_point(0, left());
    sim.step(0.0);
    is(sim.points().get(63), [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
}
