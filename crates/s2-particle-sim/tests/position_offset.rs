//! `C_INIT_PositionOffset` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim, Tables};

const SEED: u32 = 100;

fn system(count: f64, radius: f64, fields: Vec<(&str, Node)>) -> s2_particle::ParticleFile {
    let inits = vec![init(Attribute::RADIUS, num(radius)), class("C_INIT_PositionOffset", fields)];
    effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(inits))])
}

fn run(count: f64, fields: Vec<(&str, Node)>) -> Sim {
    let mut sim = sim(&system(count, 10.0, fields), SEED);
    sim.step(FRAME);
    sim
}

fn literal(v: [f64; 3]) -> Node {
    nums(&v)
}

fn up_to(max: [f64; 3]) -> Vec<(&'static str, Node)> {
    vec![("m_OffsetMax", literal(max))]
}

/// The draw of channel `k` of the particle that takes queries from `query` on: the seed counts twice.
fn draw(query: i32, k: i32) -> f32 {
    Tables::substitute().random(2 * SEED as i32 + query + k)
}

fn at(sim: &Sim, i: usize) -> [f32; 3] {
    let p = sim.particles().vector(Attribute::POSITION, i);
    assert_eq!(p, sim.particles().vector(Attribute::PREVIOUS_POSITION, i));
    p
}

fn offset(query: i32, max: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| max[k] * draw(query, k as i32))
}

// 13A94F: three draws per particle, one component each.
#[test]
fn each_particle_takes_three_draws() {
    let sim = run(5.0, up_to([2.0, 4.0, 8.0]));
    for i in 0..5 {
        assert_eq!(at(&sim, i), offset(3 * i as i32, [2.0, 4.0, 8.0]), "{i}");
    }
    assert_eq!(sim.random().queries(), 15);
}

#[test]
fn equal_ends_give_the_offset_and_still_draw() {
    let sim = run(2.0, vec![("m_OffsetMin", literal([1.0, 2.0, 3.0])), ("m_OffsetMax", literal([1.0, 2.0, 3.0]))]);
    assert_eq!([at(&sim, 0), at(&sim, 1)], [[1.0, 2.0, 3.0]; 2]);
    assert_eq!(sim.random().queries(), 6);
}

// 13A9DA
#[test]
fn a_proportional_offset_counts_in_radii() {
    let mut fields = up_to([2.0, 4.0, 8.0]);
    fields.push(("m_bProportional", yes()));
    let sim = run(1.0, fields);
    assert_eq!(at(&sim, 0), offset(0, [2.0, 4.0, 8.0]).map(|v| v * 10.0));
}

// 13AA03
#[test]
fn a_local_offset_turns_with_the_control_point() {
    let mut fields = vec![("m_OffsetMin", literal([1.0, 0.0, 0.0])), ("m_OffsetMax", literal([1.0, 0.0, 0.0]))];
    fields.push(("m_bLocalCoords", yes()));
    let mut sim = sim(&system(1.0, 1.0, fields), SEED);
    sim.set_point(0, ControlPoint { position: [5.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] });
    sim.step(FRAME);
    // Only the rotation counts, not the place of the point.
    let p = at(&sim, 0);
    assert!(p.iter().zip([0.0, 1.0, 0.0]).all(|(a, b)| (a - b).abs() < 1e-6), "{p:?}");
}

// 13B246: in groups the last of four neighbours draws first; what is left over runs one by one.
#[test]
fn a_group_draws_backwards() {
    let mut sim = unseeded(&system(18.0, 1.0, up_to([1.0, 1.0, 1.0])), SEED);
    sim.step(FRAME);
    let order = |i: usize| if i < 16 { i / 4 * 4 + 3 - i % 4 } else { i };
    for i in 0..18 {
        assert_eq!(at(&sim, i), offset(3 * order(i) as i32, [1.0; 3]), "{i}");
    }
}

fn even(seed: i64) -> (&'static str, Node) {
    ("m_randomnessParameters", obj(vec![("m_bDistributeEvenly", yes()), ("m_nSeed", int(seed))]))
}

/// Digits mirrored behind the point, for the numbers 5 to 8.
const EVEN: [[f32; 3]; 4] =
    [[0.625, 2.0 / 3.0 + 1.0 / 9.0, 0.04], [0.375, 2.0 / 9.0, 0.24], [0.875, 1.0 / 3.0 + 2.0 / 9.0, 0.44], [0.0625, 2.0 / 3.0 + 2.0 / 9.0, 0.64]];

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6), "{a:?} {b:?}");
}

// 13A84B
#[test]
fn evenly_spread_offsets_take_no_draws() {
    let mut fields = up_to([1.0, 1.0, 1.0]);
    fields.push(even(5));
    let file = system(4.0, 1.0, fields);
    assert!(reasons(&file).is_empty());
    let mut sim = unseeded(&file, SEED);
    sim.step(FRAME);
    for (i, expected) in EVEN.into_iter().enumerate() {
        close(at(&sim, i), expected);
    }
    assert_eq!(sim.random().queries(), 0);
}

// A0F50
#[test]
fn evenly_spread_offsets_count_the_frames_before_and_the_own_batch() {
    let mut fields = up_to([1.0, 1.0, 1.0]);
    fields.push(even(5));
    let late = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(0.09))]);
    let emitters = arr(vec![burst(2.0), burst(1.0), late]);
    let file = effect(vec![("m_Emitters", emitters), ("m_Initializers", arr(vec![class("C_INIT_PositionOffset", fields)]))]);
    let offsets = |mut sim: Sim| {
        sim.step(0.05);
        sim.step(0.05);
        [0, 1, 2, 3].map(|i| at(&sim, i))
    };
    // The second emitter's first is 5 again; a frame later three were there before.
    let batches = offsets(unseeded(&file, SEED));
    batches.into_iter().zip([EVEN[0], EVEN[1], EVEN[0], EVEN[3]]).for_each(|(a, b)| close(a, b));
    let single = offsets(sim(&file, SEED));
    single.into_iter().zip([EVEN[0], EVEN[0], EVEN[0], EVEN[3]]).for_each(|(a, b)| close(a, b));
}

// 13A67C: one at a time, every particle is the first neighbour of new random bounds.
#[test]
fn random_bounds_are_drawn_for_each_single_particle() {
    let bound = obj(vec![("m_nType", s("PVEC_TYPE_RANDOM_UNIFORM")), ("m_vRandomMin", literal([0.0; 3])), ("m_vRandomMax", literal([1.0; 3]))]);
    let same = vec![("m_OffsetMin", bound), ("m_OffsetMax", literal([0.0; 3]))];
    let sim = run(2.0, same);
    let t = Tables::substitute();
    for i in 0..2 {
        // 12 numbers for the bound of four neighbours, then 3 for the particle.
        let first = 15 * i as i32;
        let expected = std::array::from_fn(|k| {
            let low = t.random(SEED as i32 + first + 4 * k as i32);
            (0.0 - low) * draw(first + 12, k as i32) + low
        });
        assert_eq!(at(&sim, i), expected, "{i}");
    }
}

// 13A683: a bound that differs between particles is read from the start of the system. Seeded, every particle is a call
// of its own, so each one reads particle 0.
#[test]
fn bounds_are_read_from_the_first_particle_on() {
    let radius = obj(vec![("m_nType", s("PF_TYPE_PARTICLE_FLOAT")), ("m_nScalarAttribute", int(3)), ("m_nMapType", s("PF_MAP_TYPE_DIRECT"))]);
    let along_x = obj(vec![
        ("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")),
        ("m_FloatComponentX", radius),
        ("m_FloatComponentY", num(0.0)),
        ("m_FloatComponentZ", num(0.0)),
    ]);
    let inits =
        vec![init(Attribute::RADIUS, uniform(1.0, 2.0)), class("C_INIT_PositionOffset", vec![("m_OffsetMin", along_x.clone()), ("m_OffsetMax", along_x)])];
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(3.0)])), ("m_Initializers", arr(inits))]), SEED);
    sim.step(FRAME);
    let radii = sim.floats(Attribute::RADIUS);
    assert!(radii[0] != radii[1]);
    for i in 0..3 {
        assert_eq!(at(&sim, i), [radii[0], 0.0, 0.0], "{i}");
    }
}
