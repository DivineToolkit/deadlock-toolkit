//! Classes that few effects use, in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim, Stop};

/// Particles in a row, 10 apart from x = 0.
fn row(count: f64, inits: Vec<Node>, list: &'static str, rare: Node) -> Sim {
    let places = (0..count as i64).map(|i| obj(vec![("m_nControlPoint", int(9)), ("m_vOffset", nums(&[10.0 * i as f64, 0.0, 0.0]))])).collect();
    let all = [vec![class("C_INIT_PointList", vec![("m_pointList", arr(places))])], inits].concat();
    let mut members = vec![("m_Emitters", arr(vec![burst(count)]))];
    if list == "m_Initializers" {
        members.push((list, arr([all, vec![rare]].concat())));
    } else {
        members.extend([("m_Initializers", arr(all)), (list, arr(vec![rare]))]);
    }
    let file = effect(members);
    assert_eq!(reasons(&file), []);
    // With an explicit seed the initializers would run for one particle at a time.
    unseeded(&file, 5)
}

fn floats(sim: &Sim, a: Attribute) -> Vec<f32> {
    (0..sim.count()).map(|i| sim.particles().float(a, i)).collect()
}

fn vectors(sim: &Sim, a: Attribute) -> Vec<[f32; 3]> {
    (0..sim.count()).map(|i| sim.particles().vector(a, i)).collect()
}

fn field(a: Attribute) -> Node {
    int(a.index() as i64)
}

#[test]
fn one_number_for_all_new_particles() {
    let rare = class("C_INIT_InitFloatCollection", vec![("m_InputValue", uniform(1.0, 9.0)), ("m_nOutputField", field(Attribute::RADIUS))]);
    let mut sim = row(3.0, vec![], "m_Initializers", rare);
    sim.step(FRAME);
    let r = floats(&sim, Attribute::RADIUS);
    assert!((1.0..9.0).contains(&r[0]) && r == [r[0]; 3], "{r:?}");
}

// 146700
#[test]
fn a_point_s_number_is_shown_digit_by_digit() {
    let rare = class("C_INIT_SequenceFromCP", vec![("m_nCP", int(4)), ("m_vecOffset", nums(&[0.0, 2.0, 0.0]))]);
    let mut sim = row(3.0, vec![], "m_Initializers", rare);
    sim.set_point(4, ControlPoint::at([42.0, 0.0, 0.0]));
    sim.step(FRAME);
    assert_eq!(floats(&sim, Attribute::SEQUENCE)[..2], [2.0, 4.0]);
    assert_eq!(vectors(&sim, Attribute::POSITION)[..2], [[0.0, 1.0, 0.0], [10.0, -1.0, 0.0]]);
}

// 159390
#[test]
fn a_particle_too_close_to_another_dies() {
    let alive = |distance| {
        let rare = class("C_INIT_DistanceToNeighborCull", vec![("m_flDistance", num(distance)), ("m_nFieldModify", int(19))]);
        let mut sim = row(4.0, vec![], "m_Initializers", rare);
        sim.step(FRAME);
        floats(&sim, Attribute::LIFETIME).iter().filter(|l| **l > 0.0).count()
    };
    assert_eq!([alive(5.0), alive(15.0)], [4, 1]);
}

// 113F60
#[test]
fn a_force_of_each_particle_s_own() {
    let rare = class("C_OP_PerParticleForce", vec![("m_flForceScale", num(2.0)), ("m_vForce", nums(&[0.0, 0.0, 30.0]))]);
    let e = effect(vec![
        ("m_Emitters", arr(vec![burst(1.0)])),
        ("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![])])),
        ("m_ForceGenerators", arr(vec![rare])),
    ]);
    assert_eq!(reasons(&e), []);
    let mut sim = sim(&e, 5);
    for _ in 0..3 {
        sim.step(FRAME);
    }
    let [x, y, z] = vectors(&sim, Attribute::POSITION)[0];
    assert!(x == 0.0 && y == 0.0 && z > 0.0, "{z}");
}

// 1CBAE0
#[test]
fn a_vector_points_at_the_next_particle() {
    let rare = |previous: bool| {
        let mut fields = vec![("m_nFieldOutput", field(Attribute::NORMAL)), ("m_flInterpolation", num(1.0))];
        fields.extend(previous.then(|| ("m_bPrevious", yes())));
        let mut sim = row(3.0, vec![], "m_Operators", class("C_OP_PointVectorAtNextParticle", fields));
        sim.step(FRAME);
        sim.step(FRAME);
        vectors(&sim, Attribute::NORMAL)
    };
    assert_eq!(rare(false), [[1.0, 0.0, 0.0]; 3]);
    assert_eq!(rare(true), [[-1.0, 0.0, 0.0]; 3]);
}

#[test]
fn a_part_of_a_vector_and_the_way_to_a_line() {
    let of = |rare| {
        let mut sim = row(3.0, vec![], "m_Operators", rare);
        sim.set_point(1, ControlPoint::at([0.0, -5.0, 0.0]));
        sim.set_point(2, ControlPoint::at([0.0, 5.0, 0.0]));
        sim.step(FRAME);
        sim.step(FRAME);
        floats(&sim, Attribute::RADIUS)
    };
    let to = || ("m_nFieldOutput", field(Attribute::RADIUS));
    let part = class("C_OP_RemapVectorComponentToScalar", vec![("m_nFieldInput", field(Attribute::POSITION)), to(), ("m_nComponent", int(0))]);
    assert_eq!(of(part), [0.0, 10.0, 20.0]);
    let range = vec![
        ("m_nCP0", int(1)),
        ("m_nCP1", int(2)),
        ("m_bInfiniteLine", yes()),
        ("m_flMinInputValue", num(0.0)),
        ("m_flMaxInputValue", num(20.0)),
        ("m_flMinOutputValue", num(0.0)),
        ("m_flMaxOutputValue", num(1.0)),
        to(),
    ];
    assert_eq!(of(class("C_OP_RemapDistanceToLineSegmentToScalar", range)), [0.0, 0.5, 1.0]);
    // What a file leaves out: from the point 0 to itself, up to 100 away (`272300`).
    assert_eq!(of(class("C_OP_RemapDistanceToLineSegmentToScalar", vec![("m_nFieldOutput", field(Attribute::RADIUS))])), [0.0, 0.1, 0.2]);
}

// 200CA0
#[test]
fn a_point_s_way_is_every_particle_s_vector() {
    let fields = vec![("m_nControlPoint", int(1)), ("m_nFieldOutput", field(Attribute::NORMAL)), ("m_bNormalize", yes()), ("m_flScale", num(3.0))];
    let mut sim = row(2.0, vec![], "m_Operators", class("C_OP_RemapCPVelocityToVector", fields));
    for i in 0..4 {
        sim.set_point(1, ControlPoint::at([0.0, i as f32, 0.0]));
        sim.step(FRAME);
    }
    assert_eq!(vectors(&sim, Attribute::NORMAL), [[0.0, 3.0, 0.0]; 2]);
}

// 26D470
#[test]
fn a_range_of_particles_is_held_at_a_point() {
    let fields = vec![("m_nMinCol", int(1)), ("m_nMaxCol", int(1)), ("m_nControlPoint", int(1)), ("m_flBlendValue", num(0.0))];
    let mut sim = row(3.0, vec![], "m_Operators", class("C_OP_LockPoints", fields));
    sim.set_point(1, ControlPoint::at([0.0, 7.0, 0.0]));
    sim.step(FRAME);
    sim.step(FRAME);
    assert_eq!(vectors(&sim, Attribute::POSITION), [[0.0; 3], [0.0, 7.0, 0.0], [20.0, 0.0, 0.0]]);
}

// 1E5AF0
#[test]
fn particles_go_back_to_their_place_beside_a_point() {
    let mut sim = row(2.0, vec![], "m_Operators", class("C_OP_LerpToInitialPosition", vec![("m_vecScale", nums(&[1.0, 1.0, 1.0]))]));
    sim.step(FRAME);
    sim.step(FRAME);
    sim.set_point(0, ControlPoint::at([0.0, 0.0, 8.0]));
    sim.step(FRAME);
    // The first one was created at the point: its cache of 0 is still taken for empty, so it is filled anew.
    assert_eq!(vectors(&sim, Attribute::POSITION), [[0.0; 3], [10.0, 0.0, 8.0]]);
}

// 1D61E0
#[test]
fn a_system_freezes_a_while_after_the_stop() {
    let mut sim = row(1.0, vec![], "m_Operators", class("C_OP_EndCapTimedFreeze", vec![("m_flFreezeTime", num(0.05))]));
    let ages = |sim: &mut Sim| {
        for _ in 0..30 {
            sim.step(FRAME);
        }
        sim.time().current
    };
    let before = ages(&mut sim);
    sim.stop(Stop { play_endcap: true, ..Stop::default() });
    let after = ages(&mut sim);
    assert!(after > before + 0.05 && after < before + 0.1, "{before} {after}");
    assert_eq!(ages(&mut sim), after);
}
