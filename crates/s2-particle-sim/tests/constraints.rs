//! Constraints inside the movement of a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::Attribute;

fn within(point: i64, max: f64, more: Vec<(&'static str, Node)>) -> Node {
    let at = obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(point))]);
    class("C_OP_ConstrainDistance", [vec![("m_nControlPointNumber", at), ("m_fMinDistance", num(0.0)), ("m_fMaxDistance", num(max))], more].concat())
}

/// Where a falling particle is after a second, with point 1 ten units above the origin.
fn fall(passes: i64, constraints: Vec<Node>) -> [f32; 3] {
    let movement = class("C_OP_BasicMovement", vec![("m_Gravity", nums(&[0.0, 0.0, -400.0])), ("m_nMaxConstraintPasses", int(passes))]);
    let mut sim = sim(
        &effect(vec![
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(9.0))])),
            ("m_Operators", arr(vec![movement])),
            ("m_Constraints", arr(constraints)),
        ]),
        1,
    );
    sim.set_point(1, s2_particle_sim::ControlPoint::at([0.0, 0.0, 10.0]));
    (0..60).for_each(|_| _ = sim.step(FRAME));
    sim.particles().vector(Attribute::POSITION, 0)
}

#[test]
fn a_constraint_holds_what_movement_carries_away() {
    let [_, _, free] = fall(3, vec![]);
    assert!(free < -150.0);
    let [x, y, z] = fall(3, vec![within(0, 5.0, vec![])]);
    assert!([x, y] == [0.0; 2] && (z + 5.0).abs() < 1e-3, "{z}");
    // Neither without passes nor turned off.
    assert_eq!(fall(0, vec![within(0, 5.0, vec![])])[2], free);
    assert_eq!(fall(3, vec![within(0, 5.0, vec![("m_flOpStrength", num(0.0))])])[2], free);
}

#[test]
fn constraints_take_turns_until_the_passes_are_over() {
    // At most 7 from both 0 and 10: each pulls it out of the other's reach only as far as the passes go.
    let both = |passes| fall(passes, vec![within(1, 7.0, vec![]), within(0, 2.0, vec![])])[2];
    assert!((both(3) - 2.0).abs() < 1e-3, "{}", both(3));
    let one_way = |passes| fall(passes, vec![within(0, 2.0, vec![]), within(1, 7.0, vec![])])[2];
    assert!((one_way(1) - 3.0).abs() < 1e-3 && (one_way(2) - 3.0).abs() < 1e-3, "{} {}", one_way(1), one_way(2));
}
