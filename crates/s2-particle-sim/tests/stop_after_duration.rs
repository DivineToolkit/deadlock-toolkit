//! `C_OP_StopAfterCPDuration` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::Sim;

/// One particle and the class, which stops after 0.05 s: in the fourth frame of 1/60 s.
fn run(mut fields: Vec<(&str, Node)>, frames: usize) -> Sim {
    fields.push(("m_flDuration", num(0.05)));
    let stop = class("C_OP_StopAfterCPDuration", fields);
    let mut sim = sim(&effect(vec![("m_PreEmissionOperators", arr(vec![stop])), ("m_Emitters", arr(vec![burst(1.0)]))]), 1);
    for _ in 0..frames {
        sim.step(FRAME);
    }
    sim
}

// 287910: older than the duration, not as old.
#[test]
fn the_system_stops_once_it_is_older() {
    assert!(!run(vec![], 2).is_stopped());
    let sim = run(vec![], 4);
    assert!(sim.is_stopped());
    assert_eq!(sim.count(), 1);
}

#[test]
fn it_can_clear_the_system_at_once() {
    let sim = run(vec![("m_bDestroyImmediately", yes())], 4);
    assert!(sim.is_stopped() && sim.is_finished());
    assert_eq!(sim.count(), 0);
}
