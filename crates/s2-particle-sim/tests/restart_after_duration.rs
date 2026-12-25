//! `C_OP_RestartAfterDuration` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{ControlPoint, Sim, Stop};

const STEP: f32 = 0.0625;

/// One particle a start here, and one in each child; the class starts again 0.1 s after the last time.
fn play_on(mut fields: Vec<(&str, Node)>) -> Sim {
    fields.extend([("m_flDurationMin", num(0.1)), ("m_flDurationMax", num(0.1))]);
    let system = |more: Vec<(&str, Node)>| {
        let own = vec![("m_nMaxParticles", int(64)), ("m_flConstantLifespan", num(100.0)), ("m_Emitters", arr(vec![burst(1.0)]))];
        effect(own.into_iter().chain(more).collect())
    };
    let child = |name: &str| obj(vec![("m_ChildRef", res(name))]);
    let again = class("C_OP_RestartAfterDuration", fields);
    let root = system(vec![("m_Operators", arr(vec![again])), ("m_Children", arr(vec![child("a"), child("b")]))]);
    play(&vec![("root", root), ("a", system(vec![("m_nGroupID", int(1))])), ("b", system(vec![]))])
}

fn counts(sim: &mut Sim, frames: usize) -> Vec<Vec<usize>> {
    let mut all = vec![];
    for _ in 0..frames {
        sim.step(STEP);
        all.push(sim.systems().iter().map(|s| s.count()).collect());
    }
    all
}

// 1FA0D6: later than the duration, so at 0.125, 0.25 and 0.375; the emitters follow in the next frame.
#[test]
fn the_functions_begin_anew_again_and_again() {
    let own: Vec<_> = counts(&mut play_on(vec![]), 7).iter().map(|c| c[0]).collect();
    assert_eq!(own, [1, 1, 2, 2, 3, 3, 4]);
}

#[test]
fn only_the_children_of_the_group() {
    let mut sim = play_on(vec![("m_bOnlyChildren", yes()), ("m_nChildGroupID", int(1))]);
    let last = counts(&mut sim, 7).pop();
    let Some([own, a, b]) = last.as_deref() else { panic!("three systems") };
    // Each time counts from the last.
    assert_eq!((*own, *a, *b), (1, 4, 1));
}

#[test]
fn it_leaves_the_endcap() {
    let mut sim = play_on(vec![]);
    sim.start_endcap(false, true);
    let inside: Vec<_> = (0..4)
        .map(|_| {
            sim.step(STEP);
            sim.time().in_endcap
        })
        .collect();
    assert_eq!(inside, [true, false, false, false]);
}

#[test]
fn a_control_point_scales_the_duration() {
    let mut sim = play_on(vec![("m_nCP", int(2)), ("m_nCPField", int(1))]);
    sim.set_point(2, ControlPoint::at([0.0, 2.0, 0.0]));
    let own: Vec<_> = counts(&mut sim, 7).iter().map(|c| c[0]).collect();
    assert_eq!(own, [1, 1, 1, 1, 2, 2, 2]);
}

#[test]
fn a_stopped_system_is_left_alone() {
    let mut sim = play_on(vec![]);
    sim.step(STEP);
    sim.stop(Stop::default());
    assert_eq!(counts(&mut sim, 6).pop().map(|c| c[0]), Some(1));
}
