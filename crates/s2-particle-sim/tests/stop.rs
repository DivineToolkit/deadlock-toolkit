//! Stopping a system, its endcap, and when it has ended.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::{Options, Program, Sim, Tables};

const STEP: f32 = 0.0625;
const PLAY: Stop = Stop { infinite_only: false, remove_all: false, wake_on_stop: false, play_endcap: true };

fn emitting(rate: f64, mut fields: Vec<(&str, Node)>) -> Node {
    fields.push(("m_flEmitRate", num(rate)));
    class("C_OP_ContinuousEmitter", fields)
}

fn ramp(rate: f64, state: i64) -> Node {
    let radius = Attribute::RADIUS.index() as i64;
    class("C_OP_RampScalarLinearSimple", vec![("m_Rate", num(rate)), ("m_flEndTime", num(1000.0)), ("m_nField", int(radius)), ("m_nOpEndCapState", int(state))])
}

/// Particles that live long enough, from these emitters, with these operators.
fn lasting(emitters: Vec<Node>, operators: Vec<Node>) -> Sim {
    let members = vec![("m_flConstantLifespan", num(100.0)), ("m_Emitters", arr(emitters)), ("m_Operators", arr(operators))];
    sim(&effect(members), 1)
}

fn steps(sim: &mut Sim, n: usize) -> usize {
    (0..n).for_each(|_| assert_eq!(sim.step(STEP), 1));
    sim.count()
}

fn endcap(sim: &Sim) -> (bool, f32, f32) {
    let t = sim.time();
    (t.in_endcap, t.endcap_start, t.endcap_age())
}

// 3F604, 47FCE
#[test]
fn functions_switch_at_the_stop() {
    let mut sim = lasting(vec![burst(1.0)], vec![ramp(16.0, 0), ramp(-32.0, 1)]);
    // The first step finds a particle born at 0: 5 and one step's worth each.
    steps(&mut sim, 4);
    assert_eq!(sim.floats(Attribute::RADIUS), [9.0]);
    sim.stop(PLAY);
    // Nothing happens until the next step.
    assert_eq!((endcap(&sim), sim.is_stopped()), ((false, f32::MIN, 0.0), false));
    steps(&mut sim, 1);
    assert_eq!((endcap(&sim), sim.is_stopped()), ((true, 0.25, STEP), true));
    assert_eq!(sim.floats(Attribute::RADIUS), [7.0]);
    steps(&mut sim, 1);
    assert_eq!(sim.floats(Attribute::RADIUS), [5.0]);
}

#[test]
fn a_decay_can_wait_for_the_stop() {
    let waiting = class("C_OP_Decay", vec![("m_nOpEndCapState", int(1))]);
    let members = vec![("m_flConstantLifespan", num(0.1)), ("m_Emitters", arr(vec![burst(3.0)])), ("m_Operators", arr(vec![waiting]))];
    let mut sim = sim(&effect(members), 1);
    assert_eq!(steps(&mut sim, 10), 3);
    assert!(!sim.is_finished());
    sim.stop_as_abilities_do();
    assert_eq!(steps(&mut sim, 1), 0);
    assert!(sim.is_finished());
}

// 4C6E5, 4C71E
#[test]
fn only_a_stop_that_plays_the_endcap_starts_its_clock() {
    let mut sim = lasting(vec![], vec![]);
    let mut stopped = |play_endcap| {
        steps(&mut sim, 16);
        sim.stop(Stop { play_endcap, ..Stop::default() });
        steps(&mut sim, 16);
        endcap(&sim)
    };
    assert_eq!(stopped(false), (true, f32::MIN, f32::MAX));
    assert_eq!(stopped(true), (true, 3.0, 1.0));
    // An earlier start is kept.
    assert_eq!(stopped(false), (true, 3.0, 3.0));
    assert_eq!(stopped(true), (true, 7.0, 1.0));
}

// 3FE14
#[test]
fn a_restart_sets_the_endcaps_clock_to_the_start() {
    let mut sim = lasting(vec![], vec![]);
    steps(&mut sim, 2);
    sim.restart();
    assert_eq!((sim.time().previous, sim.time().previous_dt), (0.0, 0.0));
    steps(&mut sim, 16);
    sim.stop(Stop::default());
    steps(&mut sim, 16);
    assert_eq!(endcap(&sim), (true, 0.0, 2.0));
}

// 1059A0
#[test]
fn a_continuous_emitter_ends_with_the_stop() {
    let mut sim = lasting(vec![emitting(16.0, vec![])], vec![]);
    assert_eq!(steps(&mut sim, 4), 4);
    sim.stop(PLAY);
    assert_eq!(steps(&mut sim, 4), 4);
    // One that ends by itself goes on when only the endless are to stop.
    let mut both = lasting(vec![emitting(16.0, vec![]), emitting(16.0, vec![("m_flEmissionDuration", num(0.5))])], vec![]);
    assert_eq!(steps(&mut both, 4), 8);
    both.stop(Stop { infinite_only: true, ..PLAY });
    assert_eq!(steps(&mut both, 2), 10);
    assert_eq!(steps(&mut both, 10), 12);
}

// 1059BE, 107890
#[test]
fn a_last_emission_can_be_forced() {
    let forced = |rate, more: Vec<(&'static str, Node)>| {
        let mut fields = vec![("m_bForceEmitOnLastUpdate", yes())];
        fields.extend(more);
        let mut sim = lasting(vec![emitting(rate, fields)], vec![]);
        let before = steps(&mut sim, 2);
        sim.stop(PLAY);
        [before, steps(&mut sim, 1), steps(&mut sim, 3)]
    };
    // The step's own amount, or 1 when that is less.
    assert_eq!(forced(32.0, vec![]), [4, 6, 6]);
    assert_eq!(forced(1.0, vec![]), [0, 1, 1]);
    // Shut out by its gate it never comes.
    assert_eq!(forced(32.0, vec![("m_nOpEndCapState", int(0))]), [4, 4, 4]);
    // The engine restarts by a stop of its own, which asks for one too (3FCB0).
    let mut sim = lasting(vec![emitting(1.0, vec![("m_bForceEmitOnLastUpdate", yes())])], vec![]);
    steps(&mut sim, 1);
    sim.restart();
    assert_eq!([steps(&mut sim, 1), steps(&mut sim, 1)], [1, 1]);
}

// 1039B0
#[test]
fn a_burst_survives_a_stop_before_the_first_step() {
    let start = |at: f64| class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(3.0)), ("m_flStartTime", num(at))]);
    let count = |at: f64, stop: Stop| {
        let mut sim = lasting(vec![start(at)], vec![]);
        sim.stop(stop);
        steps(&mut sim, 4)
    };
    assert_eq!(count(0.0, PLAY), 3);
    assert_eq!(count(0.0, Stop { remove_all: true, ..PLAY }), 0);
    assert_eq!(count(0.1, PLAY), 0);
    assert_eq!(count(0.1, Stop { infinite_only: true, ..PLAY }), 3);
}

// 4C639
#[test]
fn a_stop_starts_a_system_that_never_ran() {
    let e = effect(vec![("m_nInitialParticles", int(2))]);
    let counts = [PLAY, Stop { remove_all: true, ..PLAY }].map(|stop| {
        let mut s = sim(&e, 1);
        s.stop_now(stop);
        s.count()
    });
    assert_eq!(counts, [2, 0]);
    // Without particles kept the start is still to come.
    let mut s = sim(&e, 1);
    s.stop(Stop { remove_all: true, ..PLAY });
    assert_eq!(steps(&mut s, 1), 2);
}

#[test]
fn particles_can_go_at_once() {
    let mut sim = lasting(vec![emitting(16.0, vec![])], vec![]);
    steps(&mut sim, 4);
    assert!(!sim.is_finished());
    sim.stop(Stop { remove_all: true, ..Stop::default() });
    assert_eq!(steps(&mut sim, 1), 0);
    assert!(sim.is_finished());
}

// 4C5DC
#[test]
fn a_frozen_system_is_cleared_without_an_endcap() {
    let members = vec![("m_flStopSimulationAfterTime", num(0.1)), ("m_Emitters", arr(vec![burst(2.0)]))];
    let mut sim = sim(&effect(members), 1);
    assert_eq!([sim.step(STEP), sim.step(STEP), sim.step(STEP)], [1, 1, 0]);
    assert!(!sim.is_finished());
    let passed_on = sim.stop_now(Stop { wake_on_stop: true, ..PLAY });
    assert_eq!(passed_on, Stop { remove_all: true, ..Stop::default() });
    assert_eq!((sim.count(), endcap(&sim), sim.is_finished()), (0, (true, f32::MIN, f32::MAX), true));
}

// 3FCB0
#[test]
fn a_restart_leaves_the_endcap() {
    let mut sim = lasting(vec![emitting(16.0, vec![]), burst(2.0)], vec![ramp(-16.0, 1)]);
    steps(&mut sim, 4);
    sim.stop(PLAY);
    assert_eq!(steps(&mut sim, 4), 6);
    // What was asked for before a restart is forgotten.
    sim.stop(PLAY);
    sim.restart();
    let mut time = Time::default();
    (time.previous, time.previous_dt, time.endcap_start) = (0.0, 0.0, 0.0);
    assert_eq!((sim.count(), sim.time(), sim.is_stopped()), (0, time, false));
    assert_eq!(steps(&mut sim, 4), 6);
    assert_eq!((sim.floats(Attribute::RADIUS), sim.is_finished()), (vec![5.0; 6], false));
}

// 107730, 1042A0
#[test]
fn an_emitter_shut_out_in_the_endcap_is_waited_for_two_seconds() {
    let shut = || vec![("m_nOpEndCapState", int(0))];
    let mut count = shut();
    count.push(("m_nParticlesToEmit", num(1.0)));
    let after = |emitter: Node| {
        let mut sim = lasting(vec![emitter], vec![]);
        sim.start_endcap(false, true);
        (1..80).find(|_| {
            sim.step(STEP);
            sim.is_finished()
        })
    };
    assert_eq!(after(emitting(16.0, shut())), Some(33));
    // This one counted its particles when it was started, at 0.
    assert_eq!(after(class("C_OP_InstantaneousEmitter", count)), Some(33));
}

#[test]
fn a_child_only_for_the_endcap_is_in_it_from_its_start() {
    let only = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(2.0)), ("m_nOpEndCapState", int(1))]);
    let mut stopped = lasting(vec![only.clone()], vec![]);
    assert_eq!(steps(&mut stopped, 2), 0);
    stopped.stop(PLAY);
    // The stop ended the emitter before it could begin.
    assert_eq!((steps(&mut stopped, 2), stopped.is_finished()), (0, true));
    let mut child = lasting(vec![only], vec![ramp(16.0, 1)]);
    child.start_endcap(false, true);
    assert_eq!((steps(&mut child, 2), endcap(&child)), (2, (true, f32::MIN, f32::MAX)));
    assert_eq!(child.floats(Attribute::RADIUS), [7.0; 2]);
}

/// Stops the system as soon as it is older than a tenth of a second.
struct Ends;

impl Operator for Ends {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        if !cx.is_stopped() && cx.time.current > 0.1 {
            cx.stop(PLAY);
        }
    }
}

static ENDS: ClassDef =
    ClassDef { name: "C_OP_SetSingleControlPointPosition", list: List::PreEmission, engine: &[], notes: &[], build: |_| Ok(Built::operator(Ends)) };

#[test]
fn an_operator_can_stop_the_system_in_the_middle_of_a_step() {
    let e = effect(vec![
        ("m_flConstantLifespan", num(100.0)),
        ("m_PreEmissionOperators", arr(vec![class(ENDS.name, vec![])])),
        ("m_Emitters", arr(vec![emitting(16.0, vec![])])),
        ("m_Operators", arr(vec![ramp(16.0, 1)])),
    ]);
    let registry: Vec<_> = s2_particle_sim::REGISTRY.iter().copied().filter(|d| d.name != ENDS.name).chain([&ENDS]).collect();
    let mut sim = Sim::new(Arc::new(Program::build_with(&e, &registry).unwrap()), Arc::new(Tables::substitute()), Options::seeded(1)).unwrap();
    assert_eq!((steps(&mut sim, 1), sim.floats(Attribute::RADIUS)), (1, vec![5.0]));
    // The second step emits no more, and its operators are in an endcap of age 0.
    assert_eq!((steps(&mut sim, 1), sim.floats(Attribute::RADIUS)), (1, vec![6.0]));
    assert_eq!(endcap(&sim), (true, 0.125, 0.0));
}

/// Stops the system at once, and counts its runs on point 3.
struct EndsAtOnce;

impl Operator for EndsAtOnce {
    type State = f32;

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, runs: &mut f32, cx: &mut StepCx, _: f32) {
        *runs += 1.0;
        cx.place_point(3, [*runs, 0.0, 0.0]);
        if !cx.is_stopped() {
            cx.stop(PLAY);
        }
    }
}

static ENDS_AT_ONCE: ClassDef = ClassDef { build: |_| Ok(Built::operator(EndsAtOnce)), ..ENDS };

// 4C63B
#[test]
fn a_stop_in_the_first_frame_starts_the_system_once_more() {
    let e = effect(vec![("m_nInitialParticles", int(2)), ("m_PreEmissionOperators", arr(vec![class(ENDS.name, vec![])]))]);
    let mut sim = Sim::new(Arc::new(Program::build_with(&e, &[&ENDS_AT_ONCE]).unwrap()), Arc::new(Tables::substitute()), Options::seeded(1)).unwrap();
    sim.step(0.0);
    assert_eq!((sim.points().get(3).position[0], sim.count()), (2.0, 2));
    sim.step(STEP);
    assert_eq!((sim.points().get(3).position[0], sim.count()), (3.0, 2));
}

#[test]
fn the_report_says_what_waits_for_the_stop() {
    let child = |name, endcap: bool| obj(vec![("m_ChildRef", res(name)), ("m_bEndCap", if endcap { yes() } else { int(0) })]);
    let children = arr(vec![child("particles/a.vpcf", false), child("particles/b.vpcf", true)]);
    let p = program(&effect(vec![("m_Children", children), ("m_Operators", arr(vec![ramp(1.0, -1), ramp(1.0, 0), ramp(1.0, 1)]))]));
    assert_eq!(p.report().functions.iter().map(|f| f.endcap_only).collect::<Vec<_>>(), [false, false, true]);
    assert_eq!(
        p.report().children.iter().map(|c| (c.name.as_str(), c.endcap_only)).collect::<Vec<_>>(),
        [("particles/a.vpcf", false), ("particles/b.vpcf", true)]
    );
}
