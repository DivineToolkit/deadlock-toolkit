//! The operators that wait for the stop by themselves.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Sim, State, Stop};

const PLAY: Stop = Stop { infinite_only: false, remove_all: false, wake_on_stop: false, play_endcap: true };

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
    // Without the endcap's clock the age is the system's.
    assert_eq!(gone(0.5, Stop::default()), Some(2.25));
    assert_eq!(gone(5.0, Stop::default()), Some(5.25));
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
