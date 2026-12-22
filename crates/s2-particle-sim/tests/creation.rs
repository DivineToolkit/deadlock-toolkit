//! Ids, salts and random integers of new particles, with this crate's own table: the rules, not the game's numbers.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, Sim, Tables};

const SCRATCH: [Attribute; 3] = [Attribute::ROTATION_SPEED, Attribute::TRAIL_LENGTH, Attribute::GLOW_ALPHA];

fn random_inits(n: usize) -> Node {
    arr(SCRATCH[..n].iter().map(|a| init(*a, uniform(0.0, 1.0))).collect())
}

/// What an even draw between 0 and 1 gives a particle with this id in input `slot`.
fn draw(seed: i32, slot: i32, id: i32, salt: i32) -> f32 {
    let t = Tables::substitute();
    let slot = (t.random(seed + slot) * -2_147_483_648.0) as i32;
    t.random(slot.wrapping_add(id + seed + salt))
}

/// The value as it ends up in the field, which passes by the field's default.
fn stored(sim: &Sim, a: Attribute, i: usize, expected: f32) {
    let v = sim.particles().float(a, i);
    // Rotation speed is stored in radians.
    let expected = if a == Attribute::ROTATION_SPEED { expected * 0.017453292 } else { expected };
    assert!((v - expected).abs() < 1e-6, "{a} {i}: {v} {expected}");
}

// 1A2C0: ids 100, 104, 108 at the three initializers, 112 afterwards.
#[test]
fn one_particle_gets_a_new_id_before_every_random_initializer() {
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", random_inits(3))]), 100);
    sim.step(FRAME);
    for (k, a) in SCRATCH.into_iter().enumerate() {
        stored(&sim, a, 0, draw(100, k as i32, 100 + 4 * k as i32, 0));
    }
    assert_eq!((ids(&sim), sim.random().id_counter(), sim.random().queries()), (vec![112], 16, 3));
}

// The second particle starts inside a block of four, so its fills cost 3 ids each.
#[test]
fn a_later_particle_uses_up_fewer_ids() {
    let later = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(0.03))]);
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(1.0), later])), ("m_Initializers", random_inits(3))]), 100);
    sim.step(FRAME);
    assert_eq!(sim.count(), 1);
    sim.step(FRAME);
    for (k, a) in SCRATCH.into_iter().enumerate() {
        stored(&sim, a, 1, draw(100, k as i32, 116 + 3 * k as i32, 0));
    }
    assert_eq!((ids(&sim), sim.random().id_counter()), (vec![112, 125], 28));
}

#[test]
fn six_particles_and_two_random_initializers() {
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(6.0)])), ("m_Initializers", random_inits(2))]), 100);
    sim.step(FRAME);
    for i in 0..6 {
        stored(&sim, SCRATCH[0], i as usize, draw(100, 0, 100 + i, 0));
        stored(&sim, SCRATCH[1], i as usize, draw(100, 1, 108 + i, 0));
    }
    assert_eq!((ids(&sim), sim.random().id_counter()), ((116..122).collect(), 24));
}

// 47F22: a pre-emission operator that ran adds 17, whether or not this crate has its class.
#[test]
fn pre_emission_operators_that_run_shift_the_draws() {
    for (extra, salt) in [(vec![], 17), (vec![("m_bDisableOperator", yes())], 0), (vec![("m_bRunOnce", yes())], 0), (vec![("m_flOpStrength", num(0.0))], 0)] {
        let pre = class("C_OP_StopAfterCPDuration", extra);
        let e = effect(vec![("m_PreEmissionOperators", arr(vec![pre])), ("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", random_inits(1))]);
        let mut sim = sim(&e, 100);
        sim.step(FRAME);
        stored(&sim, SCRATCH[0], 0, draw(100, 0, 100, salt));
    }
}

// 443E6: before initial particles every pre-emission operator counts, run or not.
#[test]
fn initial_particles_count_every_pre_emission_operator() {
    let off = class("C_OP_StopAfterCPDuration", vec![("m_flOpStrength", num(0.0))]);
    let mut sim = sim(&effect(vec![("m_nInitialParticles", int(2)), ("m_PreEmissionOperators", arr(vec![off])), ("m_Initializers", random_inits(1))]), 100);
    sim.step(0.0);
    assert_eq!(ids(&sim), [104, 105]);
    stored(&sim, SCRATCH[0], 1, draw(100, 0, 101, 17));
}

// 4821A: 0, 17, 34 for the operators, only those that ran.
#[test]
fn operators_run_with_their_own_salts() {
    let set = |strength: f64| class("C_OP_FadeOutSimple", vec![("m_flOpStrength", num(strength))]);
    let e = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Operators", arr(vec![set(1.0), set(0.0), set(1.0)]))]);
    let mut sim = sim(&e, 1);
    sim.step(FRAME);
    assert_eq!(sim.random().salt(), 34);
}

#[test]
fn without_a_reader_no_ids_are_made() {
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(3.0)])), ("m_Initializers", arr(vec![init(Attribute::RADIUS, num(2.0))]))]), 100);
    sim.step(FRAME);
    assert_eq!((sim.count(), sim.random().id_counter(), sim.particles().is_stored(Attribute::ID)), (3, 0, false));
}

// A class that is missing keeps its place: the ids and integers of the others do not move.
#[test]
fn a_missing_class_still_takes_its_ids_and_integers() {
    let missing = class("C_INIT_PositionOffset", vec![("m_flOpStrength", uniform(1.0, 1.0))]);
    let inits = arr(vec![missing, init(SCRATCH[0], uniform(0.0, 1.0))]);
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", inits)]), 100);
    sim.step(FRAME);
    stored(&sim, SCRATCH[0], 0, draw(100, 1, 104, 0));
    assert_eq!(ids(&sim), [108]);
}

#[test]
fn an_initializer_can_belong_to_one_emitter() {
    let emitter = |n: f64, index: i64| class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(n)), ("m_nEmitterIndex", int(index))]);
    let own = class("C_INIT_InitFloat", vec![("m_InputValue", num(9.0)), ("m_nAssociatedEmitterIndex", int(2))]);
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![emitter(1.0, 1), emitter(2.0, 2)])), ("m_Initializers", arr(vec![own]))]), 1);
    sim.step(FRAME);
    assert_eq!(sim.floats(Attribute::RADIUS), [5.0, 9.0, 9.0]);
}

// 1A380, 1A46D
#[test]
fn old_systems_skip_an_initializer_that_sets_nothing_new() {
    // Without a limit, or below 0, it counts for all of them.
    for (version, limit, radius) in
        [(5, Some(2), 1.0), (5, Some(1), 2.0), (5, Some(0), 2.0), (5, None, 1.0), (5, Some(-7), 1.0), (6, Some(2), 2.0), (6, None, 2.0)]
    {
        let mut members = vec![
            ("m_nBehaviorVersion", int(version)),
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Initializers", arr(vec![init(Attribute::RADIUS, num(1.0)), init(Attribute::RADIUS, num(2.0))])),
        ];
        members.extend(limit.map(|l| ("m_nFirstMultipleOverride_BackwardCompat", int(l))));
        let mut sim = sim(&file(class("CParticleSystemDefinition", members)), 1);
        sim.step(FRAME);
        assert_eq!(sim.floats(Attribute::RADIUS), [radius], "{version} {limit:?}");
    }
}

#[test]
fn a_restart_draws_new_integers_and_keeps_counting_ids() {
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", random_inits(1))]), 100);
    sim.step(FRAME);
    let first = sim.floats(SCRATCH[0]);
    sim.restart();
    assert_eq!((sim.count(), sim.time().current), (0, 0.0));
    sim.step(FRAME);
    assert_eq!((ids(&sim), sim.random().queries()), (vec![112], 2));
    assert_ne!(sim.floats(SCRATCH[0]), first);
}

// 5B308, 1A2C0
#[test]
fn particle_numbers_count_on_from_group_to_group() {
    let number = obj(vec![("m_nType", s("PF_TYPE_PARTICLE_NUMBER"))]);
    let late = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(2.0)), ("m_flStartTime", num(0.09))]);
    let e = effect(vec![("m_Emitters", arr(vec![burst(2.0), burst(3.0), late])), ("m_Initializers", arr(vec![init(Attribute::RADIUS, number)]))]);
    let mut sim = sim(&e, 1);
    sim.step(0.05);
    assert_eq!(sim.floats(Attribute::RADIUS), [0.0, 1.0, 2.0, 3.0, 4.0]);
    sim.step(0.05);
    assert_eq!(sim.floats(Attribute::RADIUS)[5..], [5.0, 6.0]);
    sim.restart();
    sim.step(0.05);
    assert_eq!(sim.floats(Attribute::RADIUS)[..2], [0.0, 1.0]);
}
