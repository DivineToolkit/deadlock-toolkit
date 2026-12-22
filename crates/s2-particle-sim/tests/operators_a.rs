//! Fades, spins, colours and locks in a running system.

mod common;

use common::*;
use s2_kv3::{Node, Val, WireType};
use s2_particle_sim::{Attribute, ControlPoint, Sim};

fn no() -> Node {
    Node::new(WireType::False, Val::None)
}

fn system(life: f64, count: f64, operators: Vec<Node>) -> Sim {
    let mut s = sim(&effect(vec![("m_flConstantLifespan", num(life)), ("m_Emitters", arr(vec![burst(count)])), ("m_Operators", arr(operators))]), 5);
    s.step(FRAME);
    s
}

// 268B70
#[test]
fn each_particle_draws_its_own_fade_out_time() {
    let fade = class("C_OP_FadeOut", vec![("m_flFadeOutTimeMin", num(0.5)), ("m_flFadeOutTimeMax", num(1.5)), ("m_bEaseInAndOut", no())]);
    let s = system(1.0, 3.0, vec![fade]);
    let alpha = s.floats(Attribute::ALPHA);
    for (i, a) in alpha.iter().enumerate() {
        // The index is the id, the seed and the salt of the first operator, which is 0.
        let time = s.random().at(s.particles().int(Attribute::ID, i) + s.random().seed()) + 0.5;
        let start = 1.0 - time;
        let want = if start < FRAME { 1.0 - ((FRAME - start) / (1.0 - start)).clamp(0.0, 1.0) } else { 1.0 };
        assert!((a - want).abs() < 1e-5, "{i}: {a} {want}");
    }
    assert!(alpha.iter().any(|a| *a != alpha[0]));
}

// 1DB500
#[test]
fn a_rotation_speed_turns_the_particle() {
    let speed = init(Attribute::ROTATION_SPEED, num(90.0));
    let spin = class("C_OP_SpinUpdate", vec![]);
    let effect = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", arr(vec![speed])), ("m_Operators", arr(vec![spin]))]);
    let mut s = sim(&effect, 5);
    s.step(FRAME);
    s.step(FRAME);
    let want = 90.0_f32.to_radians() * FRAME * 2.0;
    assert!((s.floats(Attribute::ROTATION)[0] - want).abs() < 1e-6, "{:?} {want}", s.floats(Attribute::ROTATION));
}

// 1DB1F0: with a minimum step the frame is run past, and the angle is not wrapped.
#[test]
fn a_spin_keeps_the_angle_whole_when_the_step_runs_ahead() {
    let angle = |min_step: f64| {
        let spin = class("C_OP_Spin", vec![("m_nSpinRateDegrees", int(90))]);
        let effect = effect(vec![
            ("m_flMinimumTimeStep", num(min_step)),
            ("m_flConstantRotation", num(350.0)),
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Operators", arr(vec![spin])),
        ]);
        let mut s = sim(&effect, 5);
        s.step(FRAME);
        s.floats(Attribute::ROTATION)[0]
    };
    let turned = |dt: f32| 350.0 + std::f32::consts::PI * std::f32::consts::PI * dt;
    assert!((angle(0.0) - (turned(FRAME) - std::f32::consts::TAU)).abs() < 1e-3);
    assert!((angle(0.05) - turned(0.05)).abs() < 1e-3);
}

#[test]
fn the_classes_run_with_every_field_left_out() {
    for name in
        ["C_OP_FadeInSimple", "C_OP_FadeOut", "C_OP_SpinUpdate", "C_OP_Spin", "C_OP_ColorInterpolate", "C_OP_SetFloat", "C_OP_SetVec", "C_OP_PositionLock"]
    {
        assert_eq!(reasons(&effect(vec![("m_Operators", arr(vec![class(name, vec![])]))])), [], "{name}");
    }
}

// 210D40, 2122C0: each set works on what the one before left.
#[test]
fn sets_run_in_the_order_listed() {
    let radius = |value: f64, method: &str| class("C_OP_SetFloat", vec![("m_InputValue", num(value)), ("m_nSetMethod", s(method))]);
    let tint = |value: [f64; 3], method: &str| class("C_OP_SetVec", vec![("m_InputValue", nums(&value)), ("m_nSetMethod", s(method))]);
    let after = |ops: Vec<Node>| {
        let s = system(1.0, 1.0, ops);
        (s.particles().float(Attribute::RADIUS, 0), s.particles().vector(Attribute::TINT, 0))
    };
    let replace = "PARTICLE_SET_REPLACE_VALUE";
    let add = "PARTICLE_SET_ADD_TO_CURRENT_VALUE";
    assert_eq!(after(vec![radius(4.0, replace), radius(2.0, add), tint([0.5, 0.25, 0.0], replace), tint([0.25, 0.25, 0.25], add)]), (6.0, [0.75, 0.5, 0.25]));
    assert_eq!(after(vec![radius(2.0, add), radius(4.0, replace), tint([0.25, 0.25, 0.25], add), tint([0.5, 0.25, 0.0], replace)]), (4.0, [0.5, 0.25, 0.0]));
}

// 1DD520: a particle as old as the step takes the whole move, one not yet moved nothing.
#[test]
fn particles_stay_with_a_moving_control_point() {
    let lock = class("C_OP_PositionLock", vec![]);
    let mut s = system(1.0, 1.0, vec![lock]);
    let at = |s: &Sim, a| s.particles().vector(a, 0);
    assert_eq!(at(&s, Attribute::POSITION), [0.0; 3]);
    assert!(s.set_point(0, ControlPoint::at([10.0, 0.0, -4.0])));
    s.step(FRAME);
    assert_eq!([at(&s, Attribute::POSITION), at(&s, Attribute::PREVIOUS_POSITION)], [[10.0, 0.0, -4.0]; 2]);
    s.step(FRAME);
    assert_eq!(at(&s, Attribute::POSITION), [10.0, 0.0, -4.0]);
}

// The game draws these times from a generator nothing else can repeat.
#[test]
fn a_lock_with_drawn_times_repeats_and_is_told_apart() {
    let lock = || class("C_OP_PositionLock", vec![("m_flStartTime_min", num(0.0)), ("m_flStartTime_max", num(0.5))]);
    assert_eq!(reasons(&effect(vec![("m_Operators", arr(vec![lock()]))])).len(), 1);
    let run = || {
        let mut s = system(1.0, 8.0, vec![lock()]);
        assert!(s.set_point(0, ControlPoint::at([10.0, 0.0, 0.0])));
        for _ in 0..8 {
            s.step(FRAME);
        }
        (0..8).map(|i| s.particles().vector(Attribute::POSITION, i)).collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}
