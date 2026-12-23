//! The operators that wait for the stop by themselves.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, Sim, State, Stop};

const PLAY: Stop = Stop { infinite_only: false, remove_all: false, wake_on_stop: false, play_endcap: true };
const RADIUS: Attribute = Attribute::RADIUS;

/// Steps may be a quarter of a second long.
fn system(emitters: Vec<Node>, initializers: Vec<Node>, operators: Vec<Node>) -> Sim {
    let e =
        effect(vec![("m_flMaximumTimeStep", num(0.25)), ("m_Emitters", arr(emitters)), ("m_Initializers", arr(initializers)), ("m_Operators", arr(operators))]);
    assert!(program(&e).report().functions.iter().all(|f| f.state == State::Implemented), "{:?}", program(&e).report());
    sim(&e, 1)
}

fn timed_decay(seconds: f64) -> Node {
    class("C_OP_EndCapTimedDecay", vec![("m_flDecayTime", num(seconds))])
}

/// Stops a system at 2 and says when its particles are gone.
fn gone(seconds: f64, stop: Stop) -> Option<f32> {
    let mut sim = system(vec![burst(3.0)], vec![], vec![timed_decay(seconds)]);
    (0..8).for_each(|_| assert_eq!(sim.step(0.25), 1));
    assert_eq!((sim.time().current, sim.count()), (2.0, 3));
    sim.stop(stop);
    (0..20).find_map(|_| {
        sim.step(0.25);
        assert!([0, 3].contains(&sim.count()) && sim.is_finished() == (sim.count() == 0));
        (sim.count() == 0).then(|| sim.time().current)
    })
}

// 1D6C79 to 1D6C97
#[test]
fn a_timed_decay_kills_all_once_its_time_is_over() {
    // An age of exactly the time still keeps them.
    assert_eq!(gone(0.5, PLAY), Some(2.75));
    assert_eq!(gone(0.0, PLAY), Some(2.25));
    // Without the endcap's clock every time is over (`378D5`).
    assert_eq!(gone(0.5, Stop::default()), Some(2.25));
    assert_eq!(gone(100.0, Stop::default()), Some(2.25));
    assert_eq!(gone(100.0, PLAY), None);
}

#[test]
fn a_timed_decay_waits_for_the_stop() {
    // Below 0 the time is over from the start, and still nothing happens.
    let mut sim = system(vec![burst(1.0)], vec![], vec![timed_decay(-1.0)]);
    sim.step(0.25);
    assert_eq!(sim.count(), 1);
    sim.stop(PLAY);
    sim.step(0.25);
    assert_eq!(sim.count(), 0);
}

fn lerp(goal: f64, time: f64, more: Vec<(&str, Node)>) -> Node {
    let mut fields = vec![("m_nFieldOutput", int(RADIUS.index() as i64)), ("m_flOutput", num(goal)), ("m_flLerpTime", num(time))];
    fields.extend(more);
    class("C_OP_LerpEndCapScalar", fields)
}

fn growing(rate: f64, more: Vec<(&str, Node)>) -> Node {
    let mut fields = vec![("m_Rate", num(rate)), ("m_flEndTime", num(1000.0)), ("m_nField", int(RADIUS.index() as i64))];
    fields.extend(more);
    class("C_OP_RampScalarLinearSimple", fields)
}

fn before() -> Vec<(&'static str, Node)> {
    vec![("m_nOpEndCapState", int(0))]
}

fn radii<const N: usize>(sim: &mut Sim) -> [f32; N] {
    std::array::from_fn(|_| {
        sim.step(0.25);
        sim.floats(RADIUS)[0]
    })
}

// 1D1150
#[test]
fn a_lerp_goes_from_the_value_at_its_first_run() {
    let mut sim = system(vec![burst(1.0)], vec![init(RADIUS, num(1.0))], vec![growing(2.0, before()), lerp(0.0, 0.5, vec![])]);
    assert_eq!(radii(&mut sim), [1.5, 2.0]);
    sim.stop(PLAY);
    // The first step of the endcap only takes the value: the lerp counts from there, not from the stop.
    let [a, b, c, d] = radii(&mut sim);
    assert!(a == 2.0 && (b - 1.0).abs() < 1e-6 && c.abs() < 1e-6 && d == 0.0, "{a} {b} {c} {d}");
    // What others read as the value at creation is the one taken.
    assert_eq!(sim.particles().initial_float(RADIUS, 0), 2.0);
}

#[test]
fn a_lerp_follows_its_strength_and_keeps_to_the_endcap() {
    let half = || vec![("m_flOpStrength", num(0.5))];
    let mut sim = system(vec![burst(1.0)], vec![init(RADIUS, num(1.0))], vec![lerp(2.0, 1.0, half())]);
    assert_eq!(radii(&mut sim), [1.0, 1.0]);
    sim.stop(PLAY);
    // Goals of 1, 1.25, 1.5: half way to each.
    let [a, b, c] = radii(&mut sim);
    assert!(a == 1.0 && (b - 1.125).abs() < 1e-6 && (c - 1.3125).abs() < 1e-6, "{a} {b} {c}");
}

#[test]
fn a_particle_born_later_lerps_from_its_own_value() {
    let late = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(0.5))]);
    let mut sim = system(vec![burst(1.0), late], vec![init(RADIUS, uniform(1.0, 9.0))], vec![lerp(0.0, 1.0, vec![])]);
    sim.start_endcap(false, true);
    (0..3).for_each(|_| assert_eq!(sim.step(0.25), 1));
    // Half a second after the first run at 0.25 both are half way.
    let from = [0, 1].map(|i| sim.particles().initial_float(RADIUS, i));
    assert!(from[0] != from[1] && sim.floats(RADIUS).iter().zip(from).all(|(v, from)| (v - from * 0.5).abs() < 1e-5), "{from:?}");
}

// 3FCF0 calls slot 21, which this class does not have.
#[test]
fn a_restart_does_not_make_a_lerp_take_values_again() {
    let mut sim = system(vec![burst(1.0)], vec![init(RADIUS, num(1.0))], vec![growing(4.0, before()), lerp(8.0, 1.0, vec![])]);
    assert_eq!(radii(&mut sim), [2.0, 3.0]);
    sim.stop(PLAY);
    assert_eq!(radii(&mut sim), [3.0]);
    sim.restart();
    assert_eq!(radii(&mut sim), [2.0]);
    sim.stop(PLAY);
    // It still counts from 0.75, which is to come, so it holds the value at creation.
    assert_eq!(radii(&mut sim), [1.0]);
}

// The class's slot 33 stores the value from creation on.
#[test]
fn a_lerp_of_a_value_nothing_initialized_starts_from_each_particles_own() {
    // Those that live longer grow for longer.
    let short =
        class("C_OP_RampScalarLinearSimple", vec![("m_Rate", num(4.0)), ("m_flEndTime", num(0.125)), ("m_nField", int(3)), ("m_nOpEndCapState", int(0))]);
    let mut sim = system(vec![burst(6.0)], vec![init(Attribute::LIFETIME, uniform(1.0, 9.0))], vec![short, lerp(0.0, 1.0, vec![])]);
    (0..4).for_each(|_| assert_eq!(sim.step(0.25), 1));
    let grown = sim.floats(RADIUS);
    assert!(grown[0] != grown[4] || grown[1] != grown[5], "{grown:?}");
    sim.stop(PLAY);
    sim.step(0.25);
    assert_eq!(sim.floats(RADIUS), grown);
    assert_eq!([0, 1, 4, 5].map(|i| sim.particles().initial_float(RADIUS, i)), [0, 1, 4, 5].map(|i| grown[i]));
}
