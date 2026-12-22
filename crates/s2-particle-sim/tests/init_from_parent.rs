//! `C_INIT_CreateFromParentParticles`, `153040`; the numbers are also what the engine gives for a parent and child
//! linked by hand.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle::ParticleFile;
use s2_particle_sim::{Attribute, Sim};

const STEP: f32 = 0.0625;

fn number_times(factor: f64) -> Node {
    obj(vec![("m_nType", s("PF_TYPE_PARTICLE_NUMBER")), ("m_nMapType", s("PF_MAP_TYPE_MULT")), ("m_flMultFactor", num(factor))])
}

/// Particle `n` sits at x = 10n (the engine counts twice the number here) and falls up by 1 in the first frame.
fn parent(count: f64) -> ParticleFile {
    let at = obj(vec![
        ("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")),
        ("m_FloatComponentX", number_times(5.0)),
        ("m_FloatComponentY", num(0.0)),
        ("m_FloatComponentZ", num(0.0)),
    ]);
    let place = class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", at)]);
    let keep = class(
        "C_INIT_InitVec",
        vec![("m_nOutputField", int(2)), ("m_InputValue", obj(vec![("m_nType", s("PVEC_TYPE_PARTICLE_VECTOR")), ("m_nVectorAttribute", int(0))]))],
    );
    let fall = class("C_OP_BasicMovement", vec![("m_Gravity", nums(&[0.0, 0.0, 256.0]))]);
    effect(vec![
        ("m_nMaxParticles", int(16)),
        ("m_flConstantLifespan", num(100.0)),
        ("m_Emitters", arr(vec![burst(count)])),
        ("m_Initializers", arr(vec![place, keep])),
        ("m_Operators", arr(vec![fall])),
        ("m_Children", arr(vec![obj(vec![("m_ChildRef", res("a"))])])),
    ])
}

fn child(emitter: Node, fields: Vec<(&str, Node)>) -> ParticleFile {
    effect(vec![
        ("m_nMaxParticles", int(16)),
        ("m_flConstantLifespan", num(50.0)),
        ("m_Emitters", arr(vec![emitter])),
        ("m_Initializers", arr(vec![class("C_INIT_CreateFromParentParticles", fields)])),
    ])
}

fn stream() -> Node {
    class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(64.0))])
}

fn run(count: f64, emitter: Node, fields: Vec<(&str, Node)>) -> Sim {
    let mut sim = play(&vec![("root", parent(count)), ("a", child(emitter, fields))]);
    sim.step(STEP);
    sim
}

fn of(sim: &Sim) -> &Sim {
    sim.systems()[1]
}

fn places(sim: &Sim, a: Attribute) -> Vec<[f32; 3]> {
    (0..of(sim).count()).map(|i| of(sim).particles().vector(a, i)).collect()
}

fn whole(sim: &Sim, a: Attribute) -> Vec<i32> {
    (0..of(sim).count()).map(|i| of(sim).particles().int(a, i)).collect()
}

#[test]
fn the_parents_particles_are_taken_in_turn() {
    let sim = run(3.0, burst(5.0), vec![("m_bSubFrame", Node::new(s2_kv3::WireType::False, s2_kv3::Val::None))]);
    let at = |x: f32| [x, 0.0, 1.0];
    assert_eq!(places(&sim, Attribute::POSITION), [at(0.0), at(10.0), at(20.0), at(0.0), at(10.0)]);
    assert_eq!(places(&sim, Attribute::PREVIOUS_POSITION), places(&sim, Attribute::POSITION));
    assert_eq!(whole(&sim, Attribute::PARENT_INDEX), [0, 1, 2, 0, 1]);
}

#[test]
fn a_particle_is_put_where_the_parent_was_at_its_birth() {
    // Born at a quarter, a half, three quarters and the end of the step.
    let sim = run(4.0, stream(), vec![("m_flVelocityScale", num(2.0))]);
    let p = places(&sim, Attribute::POSITION);
    assert_eq!(p, [[0.0, 0.0, 0.25], [10.0, 0.0, 0.5], [20.0, 0.0, 0.75], [30.0, 0.0, 1.0]]);
    // Where it was: (the parent's before - its place) times 2, plus its place.
    assert_eq!(places(&sim, Attribute::PREVIOUS_POSITION), p.map_z(|z| z - 2.0 * z));
}

trait MapZ {
    fn map_z(&self, f: impl Fn(f32) -> f32) -> Vec<[f32; 3]>;
}

impl MapZ for Vec<[f32; 3]> {
    fn map_z(&self, f: impl Fn(f32) -> f32) -> Vec<[f32; 3]> {
        self.iter().map(|[x, y, z]| [*x, *y, f(*z)]).collect()
    }
}

#[test]
fn a_part_step_lies_between_two_and_past_the_last_starts_over() {
    let sim = run(4.0, burst(6.0), vec![("m_flIncrement", num(0.75))]);
    let x: Vec<f32> = places(&sim, Attribute::POSITION).iter().map(|p| p[0]).collect();
    assert_eq!(x, [0.0, 7.5, 15.0, 22.5, 30.0, 0.0]);
    assert_eq!(whole(&sim, Attribute::PARENT_INDEX), [0, 0, 1, 2, 3, 0]);
}

#[test]
fn below_the_first_the_places_come_out_turned_round() {
    let sim = run(4.0, burst(6.0), vec![("m_flIncrement", num(-1.0))]);
    let x: Vec<f32> = places(&sim, Attribute::POSITION).iter().map(|p| p[0]).collect();
    assert_eq!(x, [0.0, 30.0, 20.0, 10.0, 0.0, 0.0]);
    assert_eq!(whole(&sim, Attribute::PARENT_INDEX), [0, -1, -2, -3, -4, -5]);
}

#[test]
fn a_random_place_draws_once_and_an_own_seed_not_from_the_counter() {
    let queries = |fields| of(&run(4.0, burst(6.0), fields)).random().queries();
    let plain = queries(vec![]);
    assert_eq!(queries(vec![("m_bRandomDistribution", yes())]), plain + 6);
    assert_eq!(queries(vec![("m_bRandomDistribution", yes()), ("m_nRandomSeed", int(7))]), plain);
    // `(int)(4 * number)` of the table at the seed, the draw's number and the class's own seed.
    let sim = run(4.0, burst(6.0), vec![("m_bRandomDistribution", yes()), ("m_nRandomSeed", int(7))]);
    let random = of(&sim).random();
    let want: Vec<i32> = (0..6).map(|n| (4.0 * random.at(random.seed() + n + 7)) as i32).collect();
    assert_eq!(whole(&sim, Attribute::PARENT_INDEX), want);
}

#[test]
fn a_parent_without_particles_leaves_nothing_to_live_for() {
    let sim = run(0.0, burst(2.0), vec![]);
    assert_eq!(places(&sim, Attribute::POSITION), [[0.0; 3]; 2]);
    assert_eq!(of(&sim).particles().float(Attribute::LIFETIME, 1), 0.0);
    // Without a parent the life is left as it was.
    let mut alone = play(&vec![("root", child(burst(2.0), vec![]))]);
    alone.step(STEP);
    assert_eq!((alone.particles().vector(Attribute::POSITION, 1), alone.particles().float(Attribute::LIFETIME, 1)), ([0.0; 3], 50.0));
}

#[test]
fn an_effect_older_than_version_9_keeps_no_parent() {
    for (version, want) in [(8, [(-1f32).to_bits() as i32; 3]), (9, [0, 1, 0])] {
        let old = file(class(
            "CParticleSystemDefinition",
            vec![
                ("m_nBehaviorVersion", int(version)),
                ("m_nMaxParticles", int(16)),
                ("m_flConstantLifespan", num(50.0)),
                ("m_Emitters", arr(vec![burst(3.0)])),
                ("m_Initializers", arr(vec![class("C_INIT_CreateFromParentParticles", vec![])])),
            ],
        ));
        let mut sim = play(&vec![("root", parent(2.0)), ("a", old)]);
        sim.step(STEP);
        assert_eq!(whole(&sim, Attribute::PARENT_INDEX), want, "{version}");
    }
}
