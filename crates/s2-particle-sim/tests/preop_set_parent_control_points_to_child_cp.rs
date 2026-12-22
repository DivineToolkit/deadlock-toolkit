//! `C_OP_SetParentControlPointsToChildCP`, `281BF0`; the numbers are also what the engine gives for a parent and
//! children linked by hand.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{ControlPoint, Sim};

const STEP: f32 = 0.0625;

/// Points 1 to 3 sit at x = 1 to 3; three children, the second of group 3.
fn run(fields: Vec<(&str, Node)>) -> Sim {
    let root = effect(vec![
        ("m_PreEmissionOperators", arr(vec![class("C_OP_SetParentControlPointsToChildCP", fields)])),
        ("m_Children", arr(["a", "b", "c"].map(|c| obj(vec![("m_ChildRef", res(c))])).to_vec())),
    ]);
    let child = |group| effect(vec![("m_nGroupID", int(group))]);
    let mut sim = play(&vec![("root", root), ("a", child(0)), ("b", child(3)), ("c", child(0))]);
    for i in 1..=3 {
        sim.set_point(i, ControlPoint { position: [i as f32, 0.0, 0.0], ..ControlPoint::default() });
    }
    sim.step(STEP);
    sim
}

/// The x of control point `i` in each child.
fn x(sim: &Sim, i: usize) -> [f32; 3] {
    [1, 2, 3].map(|c| sim.systems()[c].points().get(i).position[0])
}

#[test]
fn each_child_of_the_group_gets_the_next_point() {
    let sim = run(vec![("m_nNumControlPoints", int(3)), ("m_nFirstSourcePoint", int(1)), ("m_nChildControlPoint", int(5))]);
    let [a, b, c] = x(&sim, 5);
    assert_eq!((a, c), (1.0, 2.0));
    // The other group keeps what it has.
    assert_eq!(b, 0.0);
}

#[test]
fn no_more_points_are_given_than_asked() {
    let sim = run(vec![("m_nNumControlPoints", int(1)), ("m_nFirstSourcePoint", int(3))]);
    assert_eq!(x(&sim, 0), [3.0, 0.0, 0.0]);
}

#[test]
fn another_group_can_be_picked() {
    let sim = run(vec![("m_nNumControlPoints", int(3)), ("m_nFirstSourcePoint", int(2)), ("m_nChildGroupID", int(3))]);
    assert_eq!(x(&sim, 0), [0.0, 2.0, 0.0]);
}
