//! Which children a parent keeps going, and where it puts their control points.

mod common;

use common::*;
use s2_kv3::{Node, Val, WireType};
use s2_particle::ParticleFile;
use s2_particle_sim::{Attribute, ControlPoint, Sim};

const STEP: f32 = 0.0625;

/// One particle a step, for long.
fn child(group: i64) -> ParticleFile {
    let stream = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(16.0))]);
    effect(vec![("m_nGroupID", int(group)), ("m_flConstantLifespan", num(100.0)), ("m_Emitters", arr(vec![stream]))])
}

fn of(names: &[&str]) -> Node {
    arr(names.iter().map(|n| obj(vec![("m_ChildRef", res(n))])).collect())
}

fn part(point: i64, component: i64) -> Node {
    obj(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nControlPoint", int(point)), ("m_nVectorComponent", int(component))])
}

fn run(sim: &mut Sim, steps: usize) {
    (0..steps).for_each(|_| _ = sim.step(STEP));
}

fn counts(sim: &Sim) -> Vec<usize> {
    sim.systems()[1..].iter().map(|s| s.count()).collect()
}

/// Children 0 to 2 are of group 1, the last of none; control point 1 gives the number and the first.
fn selecting(more: Vec<(&str, Node)>) -> Sim {
    let mut fields = vec![("m_nChildGroupID", num(1.0)), ("m_nNumChildrenToEnable", part(1, 0)), ("m_nFirstChild", part(1, 1))];
    fields.extend(more);
    let root = effect(vec![("m_PreEmissionOperators", arr(vec![class("C_OP_SelectivelyEnableChildren", fields)])), ("m_Children", of(&["a", "a", "a", "b"]))]);
    play(&vec![("root", root), ("a", child(1)), ("b", child(0))])
}

fn choose(sim: &mut Sim, number: f32, first: f32, steps: usize) {
    sim.set_point(1, ControlPoint::at([number, first, 0.0]));
    run(sim, steps);
}

// 28B460
#[test]
fn a_run_of_children_from_the_first_one_goes_on() {
    let mut sim = selecting(vec![]);
    choose(&mut sim, 1.0, 1.0, 4);
    let n = counts(&sim);
    assert!(n[0] == 0 && n[1] > 0 && n[2] == 0 && n[3] > 0, "{n:?}");
}

// 28B460: without the flag a child that is stopped keeps what it has; with it, it is emptied and sleeps.
#[test]
fn a_child_is_destroyed_only_when_asked() {
    for destroy in [false, true] {
        let mut sim = selecting(if destroy { vec![("m_bDestroyImmediately", yes())] } else { vec![] });
        choose(&mut sim, 1.0, 0.0, 4);
        let had = counts(&sim)[0];
        assert!(had > 0);
        choose(&mut sim, 0.0, 0.0, 3);
        let asleep = sim.systems()[1].time().current < 0.0;
        assert_eq!((counts(&sim)[0], asleep), if destroy { (0, true) } else { (had, false) });
    }
}

// 28B460: the endcap's clock starts only if asked, and a child in its endcap is not stopped again.
#[test]
fn a_stopped_child_plays_its_endcap_once() {
    let age = |sim: &Sim| sim.systems()[1].time().endcap_age();
    let stopped = |more| {
        let mut sim = selecting(more);
        choose(&mut sim, 1.0, 0.0, 4);
        choose(&mut sim, 0.0, 0.0, 3);
        sim
    };
    let off = Node::new(WireType::False, Val::None);
    assert!(age(&stopped(vec![("m_bPlayEndcapOnStop", off)])) > 1e6);
    let mut sim = stopped(vec![("m_bPlayEndcapOnStop", yes())]);
    let before = age(&sim);
    assert!(before < 1.0, "{before}");
    choose(&mut sim, 0.0, 1.0, 8);
    assert!(age(&sim) >= before + 8.0 * STEP, "{}", age(&sim));
}

/// Four children of the group, this many of which are chosen.
fn random(number: f64) -> Sim {
    let choose = class("C_OP_ChooseRandomChildrenInGroup", vec![("m_nChildGroupID", int(0)), ("m_flNumberOfChildren", num(number))]);
    let root = effect(vec![("m_PreEmissionOperators", arr(vec![choose])), ("m_Children", of(&["a", "a", "a", "a"]))]);
    play(&vec![("root", root), ("a", child(0))])
}

// 28E810: as many as asked, a part counting as one; the others are woken and stopped.
#[test]
fn so_many_children_are_chosen_and_the_others_stopped() {
    for (number, chosen) in [(2.0, 2), (1.5, 2), (3.0, 3)] {
        let mut sim = random(number);
        run(&mut sim, 4);
        let n = counts(&sim);
        assert_eq!(n.iter().filter(|&&n| n > 0).count(), chosen, "{n:?}");
        assert!(sim.systems()[1..].iter().all(|s| s.time().current >= 0.0 && (s.count() > 0) != s.is_stopped()), "{n:?}");
    }
}

// 28E700
#[test]
fn a_restart_chooses_anew() {
    let mut sim = random(2.0);
    run(&mut sim, 4);
    sim.restart();
    run(&mut sim, 4);
    assert_eq!(counts(&sim).iter().filter(|&&n| n > 0).count(), 2, "{:?}", counts(&sim));
}

/// The places of the parent's four particles, and of point 5 of its children after two steps; the third child is of
/// another group.
fn placed(fields: Vec<(&str, Node)>) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<f32>) {
    let mut all = vec![("m_nFirstControlPoint", int(5))];
    if fields.iter().all(|(name, _)| *name != "m_nAttributeToRead") {
        all.push(("m_nAttributeToRead", int(0)));
    }
    all.extend(fields);
    let place = class("C_INIT_CreateWithinSphereTransform", vec![("m_fRadiusMin", num(10.0)), ("m_fRadiusMax", num(50.0))]);
    let root = effect(vec![
        ("m_flConstantLifespan", num(100.0)),
        ("m_Emitters", arr(vec![burst(4.0)])),
        ("m_Initializers", arr(vec![place, init(Attribute::RADIUS, uniform(1.0, 9.0))])),
        ("m_Operators", arr(vec![class("C_OP_SetPerChildControlPointFromAttribute", all)])),
        ("m_Children", of(&["a", "a", "b", "a"])),
    ]);
    let mut sim = play(&vec![("root", root), ("a", child(0)), ("b", child(1))]);
    run(&mut sim, 2);
    let p = sim.particles();
    let positions = (0..4).map(|i| p.vector(Attribute::POSITION, i)).collect();
    let radii = (0..4).map(|i| p.float(Attribute::RADIUS, i)).collect();
    (positions, sim.systems()[1..].iter().map(|s| s.points().get(5).position).collect(), radii)
}

// 1E23E0
#[test]
fn children_of_a_group_get_the_places_of_particles() {
    const NONE: [f32; 3] = [0.0; 3];
    // From the second particle, every other one, for two points.
    let (p, c, _) = placed(vec![("m_nFirstSourcePoint", int(1)), ("m_nParticleIncrement", int(2)), ("m_nNumControlPoints", int(2))]);
    assert_eq!(c, [p[1], p[3], NONE, NONE]);
    // As many as there are particles past the first source.
    let fields = vec![("m_nFirstSourcePoint", int(1)), ("m_nNumControlPoints", int(2)), ("m_bNumBasedOnParticleCount", yes())];
    let (p, c, _) = placed(fields);
    assert_eq!(c, [p[1], p[2], NONE, p[3]]);
    // A number goes to one part of the point.
    let fields = vec![("m_nNumControlPoints", int(1)), ("m_nAttributeToRead", int(3)), ("m_nCPField", int(1))];
    let (_, c, radii) = placed(fields);
    assert_eq!(c, [[0.0, radii[0], 0.0], NONE, NONE, NONE]);
}
