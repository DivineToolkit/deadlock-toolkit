//! `C_OP_ContinuousEmitter`: how many particles, born when.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, Sim};

const EMITTER: &str = "C_OP_ContinuousEmitter";

fn stream(fields: Vec<(&str, Node)>) -> Sim {
    with(vec![], fields)
}

fn with(mut system: Vec<(&str, Node)>, fields: Vec<(&str, Node)>) -> Sim {
    system.push(("m_Emitters", arr(vec![class(EMITTER, fields)])));
    sim(&effect(system), 1)
}

fn counts<const N: usize>(sim: &mut Sim, dt: [f32; N]) -> [usize; N] {
    dt.map(|dt| {
        sim.step(dt);
        sim.count()
    })
}

fn births(sim: &Sim) -> Vec<f32> {
    sim.floats(Attribute::CREATION_TIME)
}

fn close(got: &[f32], want: &[f32]) {
    assert!(got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{got:?} {want:?}");
}

/// The rate falls from 40 to `last` over the first 0.25 s.
fn falling(last: f64) -> Node {
    obj(vec![
        ("m_nType", s("PF_TYPE_COLLECTION_AGE")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_flInput0", num(0.0)),
        ("m_flInput1", num(0.25)),
        ("m_flOutput0", num(40.0)),
        ("m_flOutput1", num(last)),
    ])
}

// 25 a second over steps of 0.0625 s is 1.5625 each: 1.5625, 3.125, 4.6875 and 6.25 in all.
#[test]
fn the_fraction_is_carried_to_the_next_step() {
    let mut sim = stream(vec![("m_flEmitRate", num(25.0))]);
    assert_eq!(counts(&mut sim, [0.0625; 4]), [1, 3, 4, 6]);
}

// From 100 to 0 over the second after the start: 93.75 a second for 0.0625 s.
#[test]
fn the_rate_counts_the_age_from_the_start() {
    let rate = obj(vec![
        ("m_nType", s("PF_TYPE_COLLECTION_AGE")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_flInput0", num(0.0)),
        ("m_flInput1", num(1.0)),
        ("m_flOutput0", num(100.0)),
        ("m_flOutput1", num(0.0)),
    ]);
    let mut sim = stream(vec![("m_flEmitRate", rate), ("m_flStartTime", num(1.0))]);
    assert_eq!(counts(&mut sim, [0.0625; 17])[14..], [0, 0, 5]);
}

// Spread evenly: the last of a step at its end, none at its start.
#[test]
fn births_are_spread_over_the_step() {
    let mut sim = stream(vec![("m_flEmitRate", num(64.0))]);
    sim.step(0.0625);
    assert_eq!(births(&sim), [0.015625, 0.03125, 0.046875, 0.0625]);
    sim.step(0.03125);
    assert_eq!(births(&sim)[4..], [0.078125, 0.09375]);
    // What the carry makes one more of is spread over the step too, not born when it was due.
    let mut sim = stream(vec![("m_flEmitRate", num(24.0))]);
    assert_eq!(counts(&mut sim, [0.0625, 0.0625]), [1, 3]);
    assert_eq!(births(&sim), [0.0625, 0.09375, 0.125]);
}

// 10 a second over 0.1 s stays a hair below 1 and counts as 1: 0.001 is added before the fraction is cut off.
#[test]
fn a_hair_below_a_whole_number_counts() {
    assert_eq!(counts(&mut stream(vec![("m_flEmitRate", num(9.991))]), [0.1]), [1]);
    assert_eq!(counts(&mut stream(vec![("m_flEmitRate", num(9.985))]), [0.1]), [0]);
}

// Start 0.03125 and duration 0.09375, so from 0.03125 to 0.125 at 64 a second: 2, 4 and none.
#[test]
fn a_duration_cuts_the_first_and_the_last_step() {
    let mut sim = stream(vec![("m_flEmitRate", num(64.0)), ("m_flStartTime", num(0.03125)), ("m_flEmissionDuration", num(0.09375))]);
    assert_eq!(counts(&mut sim, [0.0625; 4]), [2, 6, 6, 6]);
    assert_eq!(births(&sim), [0.046875, 0.0625, 0.078125, 0.09375, 0.109375, 0.125]);
    // The end inside a step: 0.03125 s more at 64 a second.
    let mut sim = stream(vec![("m_flEmitRate", num(64.0)), ("m_flEmissionDuration", num(0.09375))]);
    assert_eq!(counts(&mut sim, [0.0625, 0.0625, 0.0625]), [4, 6, 6]);
    assert_eq!(births(&sim)[4..], [0.078125, 0.09375]);
}

// Without a duration the step the start lies in counts in full, with births before the start.
#[test]
fn without_a_duration_the_step_of_the_start_is_whole() {
    let mut sim = stream(vec![("m_flEmitRate", num(32.0)), ("m_flStartTime", num(0.1))]);
    assert_eq!(counts(&mut sim, [0.0625, 0.0625]), [0, 2]);
    assert_eq!(births(&sim), [0.09375, 0.125]);
}

#[test]
fn what_there_is_no_room_for_is_lost() {
    let short = ("m_flConstantLifespan", num(0.03));
    let mut sim = with(
        vec![("m_nMaxParticles", int(3)), short, ("m_Operators", arr(vec![decay()]))],
        vec![("m_flEmitRate", num(64.0)), ("m_flEmissionDuration", num(0.0625))],
    );
    // 4 are due and 3 fit: spread over the step as 3. The first is dead at its end.
    assert_eq!(counts(&mut sim, [0.0625]), [2]);
    let mut born = births(&sim);
    born.sort_by(f32::total_cmp);
    close(&born, &[0.0625 / 3.0 * 2.0, 0.0625]);
    // The fourth does not come later.
    assert_eq!(counts(&mut sim, [0.0625, 0.0625]), [0, 0]);
}

// 4 are due each step and 3 may come: the rest waits, unlike what there is no room for.
#[test]
fn a_limit_for_each_update_holds_the_rest_back() {
    let mut sim = stream(vec![("m_flEmitRate", num(64.0)), ("m_nLimitPerUpdate", int(3)), ("m_flEmissionDuration", num(0.125))]);
    assert_eq!(counts(&mut sim, [0.0625; 2]), [3, 6]);
    let mut sim = stream(vec![("m_flEmitRate", falling(0.0)), ("m_nLimitPerUpdate", int(1))]);
    assert_eq!(counts(&mut sim, [0.0625; 3]), [1, 2, 3]);
}

#[test]
fn the_first_update_can_be_made_to_emit() {
    let mut sim = stream(vec![("m_flEmitRate", num(4.0)), ("m_bForceEmitOnFirstUpdate", yes())]);
    // 0.25 a step: the one born at once counts as the one due at the fourth.
    assert_eq!(counts(&mut sim, [0.0625; 8]), [1, 1, 1, 1, 1, 1, 1, 2]);
    // Not without a rate.
    assert_eq!(counts(&mut stream(vec![("m_flEmitRate", num(0.0)), ("m_bForceEmitOnFirstUpdate", yes())]), [0.0625]), [0]);
}

#[test]
fn the_strength_scales_the_rate() {
    assert_eq!(counts(&mut stream(vec![("m_flEmitRate", num(64.0)), ("m_flOpStrength", num(0.5))]), [0.0625; 2]), [2, 4]);
    let faded = vec![("m_flEmitRate", num(64.0)), ("m_flOpStartFadeOutTime", num(0.0625)), ("m_flOpEndFadeOutTime", num(0.1))];
    assert_eq!(counts(&mut stream(faded), [0.0625; 3]), [4, 4, 4]);
}

// The rate is taken at the end of the step: 30, 20, 10 and 0 a second give 1.875, 3.125, 3.75.
#[test]
fn the_rate_can_change_with_time() {
    let mut sim = stream(vec![("m_flEmitRate", falling(0.0))]);
    assert_eq!(counts(&mut sim, [0.0625; 5]), [1, 3, 3, 3, 3]);
}

// 107730
#[test]
fn it_is_over_when_nothing_can_come_any_more() {
    let over = |fields: Vec<(&str, Node)>| {
        let system = vec![("m_flConstantLifespan", num(0.01)), ("m_Operators", arr(vec![decay()]))];
        let mut sim = with(system, fields);
        (1..=12)
            .find(|_| {
                sim.step(0.0625);
                sim.is_finished()
            })
            .unwrap_or(0)
    };
    let kill = || ("m_flEmitRate", num(1.0));
    assert_eq!(over(vec![kill()]), 0);
    // The step has to begin after the end, 0.09375.
    assert_eq!(over(vec![kill(), ("m_flEmissionDuration", num(0.09375))]), 3);
    assert_eq!(over(vec![kill(), ("m_flOpEndFadeOutTime", num(0.09375))]), 2);
    // A rate that ends at 0 is over once it has, one that ends above is not.
    assert_eq!([over(vec![("m_flEmitRate", falling(0.0))]), over(vec![("m_flEmitRate", falling(0.5))])], [5, 0]);
    assert_eq!(over(vec![("m_flEmitRate", num(0.0))]), 1);
}

// 105A50
#[test]
fn a_restart_keeps_the_fraction_only_of_an_endless_one() {
    let after = |fields: Vec<(&str, Node)>| {
        let mut sim = stream(fields);
        sim.step(0.0625);
        sim.restart();
        counts(&mut sim, [0.0625, 0.0625])
    };
    // 1.5 a step.
    assert_eq!(after(vec![("m_flEmitRate", num(24.0))]), [2, 3]);
    assert_eq!(after(vec![("m_flEmitRate", num(24.0)), ("m_flEmissionDuration", num(5.0))]), [1, 3]);
}

// The rate takes the first random integer after the strength, the duration the next, the start time the last.
#[test]
fn its_inputs_draw_in_the_engine_s_order() {
    let fields = vec![("m_flStartTime", uniform(0.0, 0.05)), ("m_flEmissionDuration", uniform(0.05, 0.1)), ("m_flEmitRate", uniform(200.0, 400.0))];
    let mut sim = stream(fields);
    sim.step(0.1);
    sim.step(0.1);
    let r = |slot: i32| sim.random().at((sim.random().at(1 + slot) * -2_147_483_648.0) as i32 + 1);
    let (rate, duration, start) = (r(0) * 200.0 + 200.0, r(1) * 0.05 + 0.05, r(2) * 0.05);
    assert_eq!(sim.count(), (f64::from(rate * duration) + 0.001) as usize);
    let births = births(&sim);
    assert!(births.iter().all(|b| *b > start && *b <= start + duration + 1e-6), "{births:?} {start} {duration}");
    assert!((births[births.len() - 1] - (start + duration)).abs() < 1.0 / rate, "{births:?}");
}

#[test]
fn what_it_does_not_do_is_reported() {
    let told = |field: &'static str, v: Node| reasons(&effect(vec![("m_Emitters", arr(vec![class(EMITTER, vec![(field, v)])]))]));
    assert_eq!(told("m_nSnapshotControlPoint", int(2)), []);
    // Without its snapshot nothing is emitted, by a burst neither.
    assert_eq!(counts(&mut stream(vec![("m_flEmitRate", num(64.0)), ("m_nSnapshotControlPoint", int(2))]), [0.0625, 0.0625]), [0, 0]);
    let count = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(9.0)), ("m_nSnapshotControlPoint", int(2))]);
    let mut burst = sim(&effect(vec![("m_Emitters", arr(vec![count]))]), 1);
    assert_eq!(counts(&mut burst, [0.0625, 0.0625]), [0, 0]);
    assert_eq!(told("m_flScalePerParentParticle", num(1.0)), []);
    assert_eq!(told("m_bInitFromKilledParentParticles", yes()), []);
    // Without a parent it is a factor: 64 a second for 0.0625 s, halved.
    assert_eq!(counts(&mut stream(vec![("m_flEmitRate", num(64.0)), ("m_flScalePerParentParticle", num(0.5))]), [0.0625]), [2]);
    assert_eq!(told("m_bForceEmitOnLastUpdate", yes()), []);
}
