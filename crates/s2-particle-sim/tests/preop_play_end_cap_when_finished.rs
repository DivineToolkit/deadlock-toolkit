//! `C_OP_PlayEndCapWhenFinished`, `28C6B0` with `28C420`; the numbers are also what the engine gives.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::Sim;

const STEP: f32 = 0.0625;

/// Emits its three particles at once; they last `life` seconds.
fn system(life: f64, fields: Vec<(&str, Node)>, children: &[&str]) -> ParticleFile {
    effect(vec![
        ("m_nMaxParticles", int(8)),
        ("m_flConstantLifespan", num(life)),
        ("m_Emitters", arr(vec![burst(3.0)])),
        ("m_Operators", arr(vec![decay()])),
        ("m_PreEmissionOperators", arr(vec![class("C_OP_PlayEndCapWhenFinished", fields)])),
        ("m_Children", arr(children.iter().map(|c| obj(child(c))).collect())),
    ])
}

/// One whose name starts with `end` is only for the endcap.
fn child(name: &str) -> Vec<(&str, Node)> {
    let mut fields = vec![("m_ChildRef", res(name))];
    if name.starts_with("end") {
        fields.push(("m_bEndCap", yes()));
    }
    fields
}

/// The frame after which the system is stopped.
fn stopped_at(sim: &mut Sim) -> Option<usize> {
    (1..=20).find(|_| {
        sim.step(STEP);
        sim.is_stopped()
    })
}

#[test]
fn it_waits_until_the_last_particle_is_in_its_last_step() {
    let mut sim = play(&vec![("root", system(0.25, vec![], &[]))]);
    assert_eq!(stopped_at(&mut sim), Some(4));
    assert!(sim.time().in_endcap);
}

#[test]
fn the_end_of_emission_can_be_enough() {
    let fields = vec![("m_bFireOnEmissionEnd", yes())];
    let mut sim = play(&vec![("root", system(0.25, fields, &[]))]);
    assert_eq!(stopped_at(&mut sim), Some(2));
}

#[test]
fn children_are_waited_for_unless_told_otherwise() {
    let child = || effect(vec![("m_flConstantLifespan", num(0.5)), ("m_Emitters", arr(vec![burst(1.0)])), ("m_Operators", arr(vec![decay()]))]);
    let no = Node::new(s2_kv3::WireType::False, s2_kv3::Val::None);
    let mut alone = play(&vec![("root", system(0.25, vec![("m_bIncludeChildren", no)], &["a"])), ("a", child())]);
    assert_eq!(stopped_at(&mut alone), Some(4));
    let mut together = play(&vec![("root", system(0.25, vec![], &["a"])), ("a", child())]);
    // The child is a frame behind when its parent looks.
    assert_eq!(stopped_at(&mut together), Some(9));
}

// 28C42D
#[test]
fn a_child_only_for_the_endcap_is_not_waited_for() {
    let long = || effect(vec![("m_flConstantLifespan", num(100.0)), ("m_Emitters", arr(vec![burst(1.0)])), ("m_Operators", arr(vec![decay()]))]);
    let mut sim = play(&vec![("root", system(0.25, vec![], &["end"])), ("end", system(100.0, vec![], &["below"])), ("below", long())]);
    assert_eq!(stopped_at(&mut sim), Some(4));
    // Then it runs, and an operator like this one inside it fires at once.
    sim.step(STEP);
    let end = sim.children().next().unwrap();
    assert_eq!((end.is_stopped(), end.time().endcap_start), (true, 0.0));
}
