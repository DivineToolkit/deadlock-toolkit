//! `C_OP_SetSingleControlPointPosition`, and what a pre-emission operator changes for the functions after it.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::math::Vec3;
use s2_particle_sim::{Attribute, ControlPoint, Reason, Sim};

const PLACE: &str = "C_OP_SetSingleControlPointPosition";

fn place(fields: Vec<(&str, Node)>) -> Node {
    class(PLACE, fields)
}

fn placed(operators: Vec<Node>) -> Sim {
    sim(&effect(vec![("m_PreEmissionOperators", arr(operators))]), 1)
}

fn relative(point: i64) -> (&'static str, Node) {
    ("m_transformInput", obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(point))]))
}

fn at(sim: &Sim, point: usize) -> Vec3 {
    sim.points().get(point).position
}

fn by_component(x: Node, y: Node, z: Node) -> Node {
    obj(vec![("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")), ("m_FloatComponentX", x), ("m_FloatComponentY", y), ("m_FloatComponentZ", z)])
}

fn turned(position: Vec3) -> ControlPoint {
    ControlPoint { position, forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }
}

#[test]
fn without_a_transform_the_position_is_the_world_s() {
    let mut sim = placed(vec![place(vec![
        ("m_nCP1", int(3)),
        ("m_vecCP1Pos", nums(&[1.0, 2.0, 3.0])),
        ("m_transformInput", obj(vec![("m_nType", s("PT_TYPE_INVALID"))])),
    ])]);
    sim.set_point(0, turned([50.0; 3]));
    sim.set_point(3, turned([9.0; 3]));
    sim.step(0.0);
    // It only moves the point, which stays turned.
    assert_eq!(sim.points().get(3), turned([1.0, 2.0, 3.0]));
}

// Turned a quarter to the left, (10, 0, 5) of the point is (0, 10, 5) of the world.
#[test]
fn with_one_the_position_is_the_control_point_s() {
    let mut sim = placed(vec![place(vec![("m_nCP1", int(3)), ("m_vecCP1Pos", nums(&[10.0, 0.0, 5.0])), relative(2)])]);
    sim.set_point(2, turned([100.0, 200.0, 300.0]));
    sim.step(0.0);
    let got = at(&sim, 3);
    assert!(got.iter().zip([100.0, 210.0, 305.0]).all(|(a, b)| (a - b).abs() < 1e-4), "{got:?}");
    // It follows.
    sim.set_point(2, ControlPoint::at([7.0, 0.0, 0.0]));
    sim.step(0.05);
    assert_eq!(at(&sim, 3), [17.0, 0.0, 5.0]);
}

// 367F20: axes of length 2, 3 and 1 make everything three times as far.
#[test]
fn the_longest_axis_sizes_the_offset() {
    let long = ControlPoint { position: [1.0, 1.0, 1.0], forward: [2.0, 0.0, 0.0], left: [0.0, 3.0, 0.0], up: [0.0, 0.0, 1.0] };
    let unturned = obj(vec![
        ("m_nType", s("PT_TYPE_CONTROL_POINT")),
        ("m_nControlPoint", int(2)),
        ("m_bUseOrientation", Node::new(s2_kv3::WireType::False, s2_kv3::Val::None)),
    ]);
    for transform in [relative(2), ("m_transformInput", unturned)] {
        let mut sim = placed(vec![place(vec![("m_nCP1", int(3)), ("m_vecCP1Pos", nums(&[1.0, 2.0, 4.0])), transform])]);
        sim.set_point(2, long);
        sim.step(0.0);
        assert_eq!(at(&sim, 3), [4.0, 7.0, 13.0]);
    }
}

#[test]
fn a_negative_control_point_means_the_world_and_a_missing_one_nothing() {
    let mut sim = placed(vec![
        place(vec![("m_nCP1", int(3)), ("m_vecCP1Pos", nums(&[1.0, 2.0, 4.0])), relative(-1)]),
        place(vec![("m_nCP1", int(64))]),
        place(vec![("m_nCP1", int(-1))]),
    ]);
    sim.set_point(0, ControlPoint::at([50.0; 3]));
    sim.step(0.0);
    assert_eq!([at(&sim, 3), at(&sim, 0), at(&sim, 63)], [[1.0, 2.0, 4.0], [50.0; 3], [0.0; 3]]);
}

// 2831E3: the flag is looked at after the position was drawn.
#[test]
fn set_once_still_draws_and_a_restart_sets_again() {
    let draw = || by_component(varying(0.0, 1.0), num(0.0), num(0.0));
    let once = |set| {
        let mut fields = vec![("m_nCP1", int(3)), ("m_vecCP1Pos", draw())];
        fields.extend(set);
        let mut sim = placed(vec![place(fields)]);
        let xs: Vec<f32> = (0..3)
            .map(|_| {
                sim.step(0.05);
                at(&sim, 3)[0]
            })
            .collect();
        (sim, xs)
    };
    let (each, drawn) = once(None);
    let (mut sim, xs) = once(Some(("m_bSetOnce", yes())));
    // Drawn at the start and in each step.
    let r = |i: i32| sim.random().at(1 + i);
    assert_eq!(drawn, [r(1), r(2), r(3)]);
    assert_eq!(xs, [r(0); 3]);
    assert_eq!([each.random().queries(), sim.random().queries()], [4; 2]);
    let again = r(4);
    sim.restart();
    sim.step(0.0);
    assert_eq!(at(&sim, 3)[0], again);
}

// The second finds what the first did in the same step.
#[test]
fn they_run_in_their_order() {
    let chain = |first: i64, second: i64| {
        let step = |to, from| place(vec![("m_nCP1", int(to)), ("m_vecCP1Pos", nums(&[1.0, 0.0, 0.0])), relative(from)]);
        let mut sim = placed(vec![step(first, first - 1), step(second, second - 1)]);
        sim.step(0.0);
        [at(&sim, 1)[0], at(&sim, 2)[0]]
    };
    assert_eq!([chain(1, 2), chain(2, 1)], [[1.0, 2.0], [1.0, 1.0]]);
}

/// What the salt was when the one particle these give drew its radius between 0 and 1, by its first id.
fn salt(operators: Vec<Node>, particles: (&'static str, Node)) -> i32 {
    let e = effect(vec![
        ("m_flConstantRadius", num(0.0)),
        ("m_PreEmissionOperators", arr(operators)),
        ("m_Initializers", arr(vec![init(Attribute::RADIUS, uniform(0.0, 1.0))])),
        particles,
    ]);
    let mut sim = sim(&e, 100);
    sim.step(0.05);
    let radius = sim.floats(Attribute::RADIUS)[0];
    let slot = (sim.random().at(100) * -2_147_483_648.0) as i32;
    (0..100).find(|salt| sim.random().at(slot.wrapping_add(100 + 100 + salt)) == radius).unwrap_or(-1)
}

// 47668: in a step each operator that ran adds 17.
#[test]
fn an_operator_that_ran_moves_the_draws_of_the_initializers() {
    let salted = |operators| salt(operators, ("m_Emitters", arr(vec![burst(1.0)])));
    let off = || ("m_flOpStrength", num(0.0));
    let first = || ("m_bRunOnce", yes());
    assert_eq!(salted(vec![]), 0);
    assert_eq!(salted(vec![place(vec![])]), 17);
    assert_eq!(salted(vec![place(vec![]); 3]), 51);
    assert_eq!(salted(vec![place(vec![]), place(vec![off()]), place(vec![first()]), place(vec![])]), 34);
}

// 443E1: at the start each one counts, whether it ran or not.
#[test]
fn at_the_start_every_operator_moves_the_draws() {
    let salted = |operators| salt(operators, ("m_nInitialParticles", int(1)));
    assert_eq!(salted(vec![]), 0);
    assert_eq!(salted(vec![place(vec![]), place(vec![("m_flOpStrength", num(0.0))]), place(vec![("m_bRunOnce", yes())])]), 51);
}

#[test]
fn a_transform_of_another_kind_is_named() {
    let named = obj(vec![("m_nType", s("PT_TYPE_NAMED_VALUE")), ("m_NamedValue", s("x"))]);
    let e = effect(vec![("m_PreEmissionOperators", arr(vec![place(vec![("m_transformInput", named)])]))]);
    assert!(matches!(&reasons(&e)[..], [Reason::Kind { field, kind }] if field == "m_transformInput" && kind == "PT_TYPE_NAMED_VALUE"));
}
