//! Ids, salts and random integers of new particles, with this crate's own table: the rules, not the game's numbers.

mod common;

use common::*;
use s2_kv3::{Node, Val, WireType};
use s2_particle_sim::draw::DrawList;
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::{Options, Program, Sim, Tables};
use std::sync::Arc;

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

// AC3AF: a dropped initializer in front of the limit lowers it, so that it ends at the same one.
#[test]
fn a_limit_counts_initializers_that_were_dropped() {
    for (limit, radius) in [(1, 2.0), (2, 2.0), (3, 1.0)] {
        let off = class("C_INIT_InitFloat", vec![("m_bDisableOperator", yes()), ("m_nOutputField", int(4)), ("m_InputValue", num(9.0))]);
        let members = vec![
            ("m_nBehaviorVersion", int(5)),
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Initializers", arr(vec![off, init(Attribute::RADIUS, num(1.0)), init(Attribute::RADIUS, num(2.0))])),
            ("m_nFirstMultipleOverride_BackwardCompat", int(limit)),
        ];
        let mut sim = sim(&file(class("CParticleSystemDefinition", members)), 1);
        sim.step(FRAME);
        assert_eq!(sim.floats(Attribute::RADIUS), [radius], "{limit}");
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

/// Writes how each particle was reached: by a range of so many, or below 0 by so many groups.
struct Reached {
    whole: bool,
}

impl Initializer for Reached {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: Attribute::RADIUS.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        new.clone().for_each(|i| cx.particles.set_float(Attribute::RADIUS, i, new.len() as f32));
    }

    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        (groups.start * 4..groups.end * 4).for_each(|i| cx.particles.set_float(Attribute::RADIUS, i, -(groups.len() as f32)));
    }

    fn stays_whole(&self) -> bool {
        self.whole
    }
}

static ONE_BY_ONE: ClassDef =
    ClassDef { name: "C_INIT_PositionOffset", list: List::Initializers, engine: &[], notes: &[], build: |_| Ok(Built::initializer(Reached { whole: false })) };
static WHOLE: ClassDef = ClassDef { build: |_| Ok(Built::initializer(Reached { whole: true })), ..ONE_BY_ONE };

// 1A551, A0F50
#[test]
fn large_batches_go_in_groups_of_four_unless_the_seed_is_explicit() {
    let reached = |class_def: &'static ClassDef, bursts: &[f64], options| {
        let emitter = s2_particle_sim::REGISTRY.iter().find(|d| d.name == "C_OP_InstantaneousEmitter").unwrap();
        let e = effect(vec![("m_Emitters", arr(bursts.iter().map(|n| burst(*n)).collect())), ("m_Initializers", arr(vec![class(class_def.name, vec![])]))]);
        let program = Arc::new(Program::build_with(&e, &[emitter, class_def]).unwrap());
        let mut sim = Sim::new(program, Arc::new(Tables::substitute()), options).unwrap();
        sim.step(FRAME);
        sim.floats(Attribute::RADIUS)
    };
    let split = [vec![3.0; 3], vec![1.0], vec![-5.0; 20], vec![2.0; 2]].concat();
    assert_eq!(reached(&ONE_BY_ONE, &[3.0, 23.0], Options::default()), split);
    assert_eq!(reached(&ONE_BY_ONE, &[15.0], Options::default()), [15.0; 15]);
    assert_eq!(reached(&ONE_BY_ONE, &[16.0], Options::default()), [-4.0; 16]);
    assert_eq!(reached(&ONE_BY_ONE, &[3.0, 23.0], Options::seeded(1)), [1.0; 26]);
    assert_eq!(reached(&WHOLE, &[3.0, 23.0], Options::seeded(1)), split);
}

// 171790: the groups draw up to the last particle, the two left over draw once more.
#[test]
fn varying_numbers_are_shared_by_four_in_large_batches() {
    let hitbox = Attribute::new(14).unwrap();
    let inits = vec![init(Attribute::RADIUS, varying(0.0, 1.0)), init(hitbox, num(2.75))];
    let mut sim = unseeded(&effect(vec![("m_Emitters", arr(vec![burst(18.0)])), ("m_Initializers", arr(inits))]), 100);
    sim.step(FRAME);
    let t = Tables::substitute();
    let expected: Vec<f32> = (0..18).map(|i| t.random(100 + if i < 16 { i / 4 } else { 5 })).collect();
    for (r, e) in sim.floats(Attribute::RADIUS).iter().zip(&expected) {
        assert!((r - e).abs() < 1e-6, "{r} {e}");
    }
    assert_eq!(sim.random().queries(), 6);
    // Groups round whole numbers, single particles lose the fraction.
    let whole: Vec<i32> = (0..18).map(|i| sim.particles().int(hitbox, i)).collect();
    assert_eq!(whole, [vec![3; 16], vec![2; 2]].concat());
}

// 145160
#[test]
fn colours_of_large_batches_come_from_the_other_generator() {
    let colour = class("C_INIT_RandomColor", vec![("m_ColorMin", ints(&[0, 0, 0])), ("m_ColorMax", ints(&[255, 0, 255]))]);
    let mut sim = unseeded(&effect(vec![("m_Emitters", arr(vec![burst(17.0)])), ("m_Initializers", arr(vec![colour]))]), 100);
    let mut random = sim.random().clone();
    sim.step(FRAME);
    let last = random.at(100);
    let expected: Vec<f32> = (0..4).flat_map(|_| random.four()).chain([last]).collect();
    assert_eq!(sim.floats(Attribute::TINT), expected);
    assert_eq!(sim.particles().vector(Attribute::TINT, 5), [expected[5], 0.0, expected[5]]);
    assert_eq!(sim.random().queries(), 1);
}

// 132420
#[test]
fn spheres_of_large_batches_draw_points_in_a_ball() {
    let down = |v: f64| nums(&[0.0, 0.0, v]);
    let fields = vec![
        ("m_fRadiusMin", num(2.0)),
        ("m_fRadiusMax", num(4.0)),
        ("m_fSpeedMin", num(1.0)),
        ("m_fSpeedMax", num(3.0)),
        ("m_fSpeedRandExp", num(2.0)),
        ("m_LocalCoordinateSystemSpeedMin", down(-20.0)),
        ("m_LocalCoordinateSystemSpeedMax", down(-10.0)),
    ];
    let mut sim = unseeded(
        &effect(vec![("m_Emitters", arr(vec![burst(64.0)])), ("m_Initializers", arr(vec![class("C_INIT_CreateWithinSphereTransform", fields)]))]),
        100,
    );
    let mut random = sim.random().clone();
    sim.step(FRAME);
    assert_eq!(sim.random().queries(), 0);
    let mut redrawn = 0;
    for group in 0..16 {
        let mut points = [[2.0_f32; 3]; 4];
        let squares = |p: [f32; 3]| p.iter().map(|v| v * v).sum::<f32>();
        while points.iter().any(|p| squares(*p) > 1.0) {
            let drawn = [(); 3].map(|()| random.four());
            for (k, p) in points.iter_mut().enumerate().filter(|(_, p)| squares(**p) > 1.0) {
                *p = drawn.map(|d| d[k] * 2.0 - 1.0);
            }
            redrawn += 1;
        }
        let (outward, _, _, along) = (random.four(), random.four(), random.four(), random.four());
        for (k, p) in points.iter().enumerate() {
            let i = group * 4 + k;
            let length = squares(*p).sqrt();
            let speed = outward[k] * outward[k] * 2.0 + 1.0;
            let at = sim.particles().vector(Attribute::POSITION, i);
            let before = sim.particles().vector(Attribute::PREVIOUS_POSITION, i);
            for a in 0..3 {
                let d = p[a] / length;
                let falls = if a == 2 { along[k] * 10.0 - 20.0 } else { 0.0 };
                assert!((at[a] - d * (length * 2.0 + 2.0)).abs() < 1e-5, "{i} {at:?}");
                assert!((before[a] - (at[a] - (d * speed + falls) * 0.05)).abs() < 1e-5, "{i} {before:?}");
            }
        }
    }
    assert!(redrawn > 16);
}

#[test]
fn equal_numbers_repeat_a_run_and_others_do_not() {
    let colour = class("C_INIT_RandomColor", vec![("m_ColorMin", ints(&[0, 0, 0])), ("m_ColorMax", ints(&[255, 0, 255]))]);
    let run = |number| {
        let mut sim = unseeded(&effect(vec![("m_Emitters", arr(vec![burst(40.0)])), ("m_Initializers", arr(vec![colour.clone()]))]), number);
        sim.step(FRAME);
        sim.floats(Attribute::TINT)
    };
    assert_eq!(run(7), run(7));
    assert!(run(7).iter().zip(run(8)).filter(|(a, b)| **a == *b).count() < 4);
}

// 16FD70: a parent index starts as the bits of -1.0.
#[test]
fn a_whole_number_counts_as_its_bits_before_it_is_set() {
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", arr(vec![init(Attribute::PARENT_INDEX, num(3.9))]))]), 1);
    sim.step(FRAME);
    assert_eq!(sim.particles().int(Attribute::PARENT_INDEX, 0), 3);
}

// 5AE40, 16FD70: each input takes all its draws before the next one.
#[test]
fn two_varying_inputs_do_not_share_their_draws_by_turns() {
    let e = effect(vec![
        ("m_Emitters", arr(vec![burst(8.0)])),
        ("m_Initializers", arr(vec![class("C_INIT_InitFloat", vec![("m_InputValue", varying(0.0, 1.0)), ("m_InputStrength", varying(0.0, 1.0))])])),
    ]);
    let mut sim = unseeded(&e, 100);
    sim.step(FRAME);
    let t = Tables::substitute();
    for (i, r) in sim.floats(Attribute::RADIUS).into_iter().enumerate() {
        let (value, strength) = (t.random(100 + i as i32 / 4), t.random(102 + i as i32 / 4));
        assert!((r - ((value - 5.0) * strength + 5.0)).abs() < 1e-5, "{i}: {r}");
    }
    assert_eq!(sim.random().queries(), 4);
}

// Stored inputs that keep a random integer count even in a class this crate does not have.
#[test]
fn the_integers_of_a_missing_class_are_drawn() {
    let wave = class("C_INIT_RingWave", vec![("m_flInitialRadius", uniform(1.0, 2.0)), ("m_flRoll", uniform(1.0, 2.0)), ("m_flPitch", num(1.0))]);
    let e = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", arr(vec![wave, init(SCRATCH[0], uniform(0.0, 1.0))]))]);
    let program = program_without(&e, "C_INIT_RingWave");
    let mut sim = Sim::new(program, Arc::new(Tables::substitute()), Options::seeded(100)).unwrap();
    sim.step(FRAME);
    assert_eq!(sim.random().queries(), 3);
    stored(&sim, SCRATCH[0], 0, draw(100, 2, 104, 0));
}

// 132B8E: axes of another length scale the directions, in groups only.
#[test]
fn only_a_large_batch_takes_the_scale_of_its_point() {
    let farthest = |count: f64| {
        let sphere = class("C_INIT_CreateWithinSphereTransform", vec![("m_fRadiusMin", num(2.0)), ("m_fRadiusMax", num(2.0)), ("m_bLocalCoords", yes())]);
        let mut sim = unseeded(&effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(vec![sphere]))]), 1);
        sim.set_point(0, ControlPoint { position: [0.0; 3], forward: [3.0, 0.0, 0.0], left: [0.0, 3.0, 0.0], up: [0.0, 0.0, 3.0] });
        sim.step(0.05);
        let [x, y, z] = sim.particles().vector(Attribute::POSITION, 0);
        (x * x + y * y + z * z).sqrt().round()
    };
    assert_eq!([4.0, 16.0].map(farthest), [2.0, 6.0]);
}

// 13323C: in groups the point is read once, and a birth before the step counts backwards.
#[test]
fn a_large_sphere_follows_its_point_through_the_step() {
    let turned = ControlPoint { position: [10.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
    let second_batch = |start: f64, fields: Vec<(&str, Node)>| {
        let emitter =
            class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(32.0)), ("m_flStartTime", num(start)), ("m_nMaxEmittedPerFrame", int(16))]);
        let e = effect(vec![("m_Emitters", arr(vec![emitter])), ("m_Initializers", arr(vec![class("C_INIT_CreateWithinSphereTransform", fields)]))]);
        let mut sim = unseeded(&e, 1);
        sim.step(0.05);
        sim.set_point(0, turned);
        sim.step(0.05);
        sim.particles().vector(Attribute::POSITION, sim.count() - 1).map(|v| (v * 1000.0).round() / 1000.0)
    };
    assert_eq!(second_batch(0.075, vec![]), [5.0, 0.0, 0.0]);
    assert_eq!(second_batch(0.0, vec![]), [-10.0, 0.0, 0.0]);
    let along = |abs: f64| {
        vec![
            ("m_fRadiusMin", num(2.0)),
            ("m_fRadiusMax", num(2.0)),
            ("m_vecDistanceBias", nums(&[1.0, 0.0, 0.0])),
            ("m_vecDistanceBiasAbs", nums(&[abs, 0.0, 0.0])),
            ("m_bLocalCoords", yes()),
        ]
    };
    // Born at the end of the step, where the point looks along y.
    assert_eq!(second_batch(0.1, along(1.0)), [10.0, 2.0, 0.0]);
    let sides: std::collections::BTreeSet<i32> = (1..=8)
        .flat_map(|number| {
            let e =
                effect(vec![("m_Emitters", arr(vec![burst(16.0)])), ("m_Initializers", arr(vec![class("C_INIT_CreateWithinSphereTransform", along(0.0))]))]);
            let mut sim = unseeded(&e, number);
            sim.step(0.05);
            (0..16).map(|i| sim.particles().vector(Attribute::POSITION, i)[0].round() as i32).collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(sides, [-2, 2].into());
}

// 38B80, 358FD0: a diffuse clamp this crate does not use takes an integer too, a texture that is off takes none.
#[test]
fn inputs_take_their_integers_in_the_order_the_class_registers_them() {
    let r = || uniform(0.0, 1.0);
    let off = obj(vec![("m_bEnabled", Node::new(WireType::False, Val::None)), ("m_hTexture", res("materials/a.vtex")), ("m_flTextureBlend", r())]);
    let on = obj(vec![("m_hTexture", res("materials/a.vtex")), ("m_flTextureBlend", r())]);
    let fields = vec![
        ("m_flMinSize", r()),
        ("m_flAddSelfAmount", r()),
        ("m_vecTexturesInput", arr(vec![off, on])),
        ("m_flDiffuseClamp", r()),
        ("m_flDiffuseAmount", r()),
    ];
    let e = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![class("C_OP_RenderSprites", fields)]))]);
    let mut sim = sim(&e, 100);
    sim.step(FRAME);
    let mut list = DrawList::default();
    sim.draw(&mut list);
    let batch = &list.sprites[0];
    let p = &batch.params;
    assert_eq!([p.diffuse, p.add_self, batch.textures[0].blend, p.min_size], [0, 2, 3, 4].map(|slot| draw(100, slot, 0, 0)));
}

/// How many numbers a system with this one draws for one particle, and whether its particles have ids.
fn drawn(list: &'static str, node: Node) -> (i32, bool) {
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(1.0)])), (list, arr(vec![node]))]), 100);
    sim.step(FRAME);
    (sim.random().queries(), sim.particles().is_stored(Attribute::ID))
}

// 358EC0: an input that is in no file and that nothing reads.
#[test]
fn a_sprite_renderer_draws_a_number_and_needs_ids() {
    let renderer = |name| drawn("m_Renderers", class(name, vec![]));
    assert_eq!([renderer("C_OP_RenderSprites"), renderer("C_OP_RenderTrails")], [(1, true), (0, false)]);
}

// The engine loads these as C_INIT_InitFloat.
#[test]
fn an_old_random_initializer_draws_only_when_it_is_random() {
    let radius = |min: f64, max: f64, more: Vec<(&str, Node)>| {
        let ends = [vec![("m_flRadiusMin", num(min)), ("m_flRadiusMax", num(max))], more].concat();
        drawn("m_Initializers", class("C_INIT_RandomRadius", ends))
    };
    assert_eq!([radius(1.0, 2.0, vec![]), radius(2.0, 2.0, vec![])], [(1, true), (0, false)]);
    // An exponent in the file always draws, 1 too.
    assert_eq!(radius(2.0, 2.0, vec![("m_flRadiusRandExponent", num(1.0))]), (1, true));
    let rotation = |ends| drawn("m_Initializers", class("C_INIT_RandomRotation", ends));
    assert_eq!([rotation(vec![]), rotation(vec![("m_flDegreesMax", num(0.0))])], [(1, true), (0, false)]);
}
