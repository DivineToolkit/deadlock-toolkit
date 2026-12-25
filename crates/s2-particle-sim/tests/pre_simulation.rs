//! `m_flPreSimulationTime`: an effect that has played for a while when it first shows (`1AB20`).

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::draw::DrawList;
use s2_particle_sim::{Attribute, Sim, Stop};

fn stream(more: Vec<(&'static str, Node)>) -> Node {
    class("C_OP_ContinuousEmitter", [vec![("m_flEmitRate", num(10.0))], more].concat())
}

fn ahead(time: f64, emitters: Vec<Node>, more: Vec<(&'static str, Node)>) -> ParticleFile {
    let living = vec![init(Attribute::LIFETIME, num(100.0))];
    effect(
        [vec![("m_flPreSimulationTime", num(time)), ("m_Emitters", arr(emitters)), ("m_Initializers", arr(living)), ("m_nMaxParticles", int(500))], more]
            .concat(),
    )
}

fn births(sim: &Sim) -> Vec<f32> {
    let mut b = sim.floats(Attribute::CREATION_TIME);
    b.sort_by(f32::total_cmp);
    b
}

fn is_near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.11
}

#[test]
fn an_endless_emitter_makes_up_for_the_last_four_seconds() {
    let mut sim = sim(&ahead(6.0, vec![stream(vec![])], vec![]), 1);
    // The first frame is all of it, whatever its length.
    assert!(sim.step(0.0) >= 40);
    assert!(is_near(sim.time().current, 6.0), "{:?}", sim.time());
    let b = births(&sim);
    assert!((40..=41).contains(&b.len()) && is_near(b[0], 2.1) && is_near(b[b.len() - 1], 6.0), "{b:?}");
    let before = sim.count();
    (0..60).for_each(|_| _ = sim.step(FRAME));
    assert!((9..=11).contains(&(sim.count() - before)) && is_near(sim.time().current, 7.0));
}

#[test]
fn nothing_is_made_before_the_start_nor_after_the_end() {
    let at = |start: f64| {
        let mut sim = sim(&ahead(3.0, vec![stream(vec![("m_flStartTime", num(start)), ("m_flEmissionDuration", num(1.0))])], vec![]), 1);
        sim.step(FRAME);
        births(&sim)
    };
    let b = at(1.5);
    assert!((9..=11).contains(&b.len()) && b[0] >= 1.5 && b[b.len() - 1] <= 2.61, "{b:?}");
    assert!(at(3.0).is_empty());
}

#[test]
fn a_burst_has_all_of_its_time_simulated() {
    let falls = class("C_OP_BasicMovement", vec![("m_Gravity", nums(&[0.0, 0.0, -1.0]))]);
    let mut sim = sim(&ahead(6.0, vec![burst(3.0)], vec![("m_Operators", arr(vec![falls]))]), 1);
    sim.step(FRAME);
    let [_, _, z] = sim.particles().vector(Attribute::POSITION, 0);
    assert!((-19.5..-17.0).contains(&z), "{z}");
    assert_eq!(sim.count(), 3);
}

#[test]
fn every_emitter_has_the_system_run_for_itself() {
    let mut sim = sim(&ahead(2.0, vec![stream(vec![]), stream(vec![])], vec![]), 1);
    sim.step(FRAME);
    // Both make particles in both runs.
    assert!((78..=84).contains(&sim.count()), "{}", sim.count());
}

#[test]
fn children_come_along_by_their_own_time() {
    let child = |name, delay| class("ParticleChildrenInfo_t", vec![("m_ChildRef", res(name)), ("m_flDelay", num(delay))]);
    let own = || {
        effect(vec![
            ("m_nMaxParticles", int(500)),
            ("m_Emitters", arr(vec![stream(vec![])])),
            ("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(100.0))])),
        ])
    };
    let children = arr(vec![child("a", 0.0), child("b", 4.5)]);
    let mut sim = play(&vec![("root", ahead(6.0, vec![burst(1.0)], vec![("m_Children", children)])), ("a", own()), ("b", own())]);
    sim.step(FRAME);
    let times: Vec<_> = sim.systems().iter().map(|s| s.time().current).collect();
    assert!(is_near(times[0], 6.0) && is_near(times[1], 6.0) && is_near(times[2], 1.5), "{times:?}");
    let counts: Vec<_> = sim.systems().iter().map(|s| s.count()).collect();
    assert!((59..=62).contains(&counts[1]) && (14..=17).contains(&counts[2]), "{counts:?}");
}

// 2E1FA0: only a frame that is drawn tells a rope what it lost.
#[test]
fn a_rope_loses_no_length_before_it_is_seen() {
    let place = class("C_INIT_CreateWithinSphereTransform", vec![("m_fRadiusMax", num(50.0))]);
    let e = effect(vec![
        ("m_flPreSimulationTime", num(6.0)),
        ("m_nMaxParticles", int(500)),
        ("m_Emitters", arr(vec![stream(vec![])])),
        ("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(0.75)), place])),
        ("m_Operators", arr(vec![decay()])),
        ("m_Renderers", arr(vec![class("C_OP_RenderRopes", vec![])])),
    ]);
    let child = class("ParticleChildrenInfo_t", vec![("m_ChildRef", res("rope"))]);
    let root = effect(vec![("m_flPreSimulationTime", num(6.0)), ("m_Children", arr(vec![child]))]);
    for mut sim in [sim(&e, 1), play(&vec![("root", root), ("rope", e)])] {
        let mut start = || {
            sim.step(FRAME);
            let mut list = DrawList::default();
            sim.systems().iter().for_each(|s| {
                if list.strips.is_empty() {
                    s.draw(&mut list)
                }
            });
            assert!(list.strips[0].records.len() > 4);
            list.strips[0].records[0].v[0]
        };
        assert_eq!(start(), 0.0);
        // From then on its texture stays where it is.
        assert!((0..30).map(|_| start()).any(|v| v > 0.0));
    }
}

// 106540: to make up for what it missed the engine first evaluates the rate, then the strength.
#[test]
fn a_rate_and_a_strength_draw_before_the_time_is_made_up_for() {
    let extra = |rate: Node, strength: Node, start: f64| {
        let fields = vec![("m_flEmitRate", rate), ("m_flOpStrength", strength), ("m_flStartTime", num(start))];
        let e = effect(vec![("m_flPreSimulationTime", num(1.0)), ("m_Emitters", arr(vec![class("C_OP_ContinuousEmitter", fields)]))]);
        let mut sim = sim(&e, 1);
        let steps = sim.step(FRAME) as i32;
        sim.random().queries() - steps
    };
    let random = || varying(1.0, 1.0);
    assert_eq!([extra(random(), num(1.0), 0.0), extra(num(1.0), random(), 0.0)], [1, 1]);
    assert_eq!(extra(random(), random(), 9.0), 0);
}

// 1059E0
#[test]
fn emission_that_starts_again_makes_up_for_it_too() {
    let play = |sleep: f64| {
        let e = effect(vec![
            ("m_nMaxParticles", int(500)),
            ("m_flNoDrawTimeToGoToSleep", num(sleep)),
            ("m_Emitters", arr(vec![stream(vec![("m_flEmissionDuration", num(50.0))])])),
            ("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(100.0))])),
        ]);
        let mut sim = sim(&e, 1);
        (0..600).for_each(|_| _ = sim.step(FRAME));
        sim.stop_now(Stop::default());
        let before = (sim.count(), sim.time().current);
        sim.start_endcap(false, false);
        assert!(is_near(sim.time().current, before.1));
        sim.count() - before.0
    };
    assert!((39..=42).contains(&play(8.0)));
    assert!((9..=12).contains(&play(1.0)));
}
