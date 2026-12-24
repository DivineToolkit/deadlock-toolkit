//! `C_OP_InheritFromParentParticles`, `1F6C30`.

mod common;

use common::*;
use s2_particle::ParticleFile;
use s2_particle_sim::{Attribute, Sim};

const STEP: f32 = 0.0625;

/// Three particles with the radii 1, 2 and 3.
fn parent() -> ParticleFile {
    let radius = obj(vec![
        ("m_nType", s("PF_TYPE_PARTICLE_NUMBER")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_flInput0", num(0.0)),
        ("m_flInput1", num(2.0)),
        ("m_flOutput0", num(1.0)),
        ("m_flOutput1", num(3.0)),
    ]);
    effect(vec![
        ("m_nMaxParticles", int(16)),
        ("m_flConstantLifespan", num(100.0)),
        ("m_Emitters", arr(vec![burst(3.0)])),
        ("m_Initializers", arr(vec![class("C_INIT_InitFloat", vec![("m_nOutputField", int(3)), ("m_InputValue", radius)])])),
        ("m_Children", arr(vec![obj(vec![("m_ChildRef", res("a"))])])),
    ])
}

fn run(scale: f64, increment: i64, random: bool, steps: usize) -> Sim {
    let inherit = class(
        "C_OP_InheritFromParentParticles",
        vec![
            ("m_nFieldOutput", int(Attribute::RADIUS.index() as i64)),
            ("m_flScale", num(scale)),
            ("m_nIncrement", int(increment)),
            ("m_bRandomDistribution", if random { yes() } else { s2_kv3::Node::new(s2_kv3::WireType::False, s2_kv3::Val::None) }),
        ],
    );
    // The class is only read up to behavior version 8.
    let child = file(class(
        "CParticleSystemDefinition",
        vec![
            ("m_nBehaviorVersion", int(8)),
            ("m_nMaxParticles", int(16)),
            ("m_flConstantLifespan", num(50.0)),
            ("m_Emitters", arr(vec![burst(5.0)])),
            ("m_Operators", arr(vec![inherit])),
        ],
    ));
    let mut sim = play(&vec![("root", parent()), ("a", child)]);
    (0..steps).for_each(|_| {
        sim.step(STEP);
    });
    sim
}

fn radii(sim: &Sim) -> Vec<f32> {
    let p = sim.systems()[1].particles();
    (0..p.len()).map(|i| p.float(Attribute::RADIUS, i)).collect()
}

#[test]
fn the_parents_particles_are_taken_in_turn_and_scaled() {
    assert_eq!(radii(&run(2.0, 1, false, 1)), [2.0, 4.0, 6.0, 2.0, 4.0]);
}

// Five particles leave the place at 2, where the next frame begins.
#[test]
fn the_next_frame_goes_on_where_the_last_ended() {
    assert_eq!(radii(&run(1.0, 1, false, 2)), [3.0, 1.0, 2.0, 3.0, 1.0]);
}

// Blocks of four are found by dividing towards 0: -2 and -3 are lanes 2 and 1 of the first block, -4 is none.
#[test]
fn a_step_back_reads_the_first_block_from_behind() {
    let got = radii(&run(1.0, -1, false, 1));
    assert_eq!([got[0], got[2], got[3], got[4]], [1.0, 3.0, 2.0, 0.0]);
}

#[test]
fn a_random_one_is_drawn_for_each() {
    let sim = run(1.0, 1, true, 1);
    assert_eq!(sim.systems()[1].random().queries(), run(1.0, 1, false, 1).systems()[1].random().queries() + 5);
    assert!(radii(&sim).iter().all(|r| [1.0, 2.0, 3.0].contains(r)));
}

// The values are the engine's own: both opacities are held within 0 and 1.
#[test]
fn an_opacity_taken_over_stays_within_0_and_1() {
    let numbered = obj(vec![
        ("m_nType", s("PF_TYPE_PARTICLE_NUMBER")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_flInput0", num(0.0)),
        ("m_flInput1", num(3.0)),
        ("m_flOutput0", num(0.25)),
        ("m_flOutput1", num(1.0)),
    ]);
    for (field, scale, expected) in [
        (Attribute::ALPHA, 2.0, [0.5, 1.0, 1.0, 1.0]),
        (Attribute::ALPHA2, 2.0, [0.5, 1.0, 1.0, 1.0]),
        (Attribute::ALPHA, -1.0, [0.0; 4]),
        (Attribute::ALPHA2, -1.0, [0.0; 4]),
    ] {
        let parent = effect(vec![
            ("m_nMaxParticles", int(16)),
            ("m_flConstantLifespan", num(100.0)),
            ("m_Emitters", arr(vec![burst(4.0)])),
            ("m_Initializers", arr(vec![init(field, numbered.clone())])),
            ("m_Children", arr(vec![obj(vec![("m_ChildRef", res("a"))])])),
        ]);
        let inherit =
            class("C_OP_InheritFromParentParticles", vec![("m_nFieldOutput", int(field.index() as i64)), ("m_flScale", num(scale)), ("m_nIncrement", int(1))]);
        let child = file(class(
            "CParticleSystemDefinition",
            vec![
                ("m_nBehaviorVersion", int(8)),
                ("m_nMaxParticles", int(16)),
                ("m_flConstantLifespan", num(50.0)),
                ("m_Emitters", arr(vec![burst(4.0)])),
                ("m_Operators", arr(vec![inherit])),
            ],
        ));
        let mut sim = play(&vec![("root", parent), ("a", child)]);
        sim.step(STEP);
        let p = sim.systems()[1].particles();
        assert_eq!((0..p.len()).map(|i| p.float(field, i)).collect::<Vec<_>>(), expected, "{field:?} {scale}");
    }
}
