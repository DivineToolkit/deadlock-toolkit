//! Constraints inside the movement of a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::{Options, Reason};

fn within(point: i64, max: f64, more: Vec<(&'static str, Node)>) -> Node {
    let at = obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(point))]);
    class("C_OP_ConstrainDistance", [vec![("m_nControlPointNumber", at), ("m_fMinDistance", num(0.0)), ("m_fMaxDistance", num(max))], more].concat())
}

/// Never content; counts its turns in the radius.
struct Restless;

static RESTLESS: ClassDef =
    ClassDef { name: "C_OP_ConstrainDistance", list: List::Constraints, engine: &[], notes: &[], build: |_| Ok(Built::constraint(Restless)) };

impl Constraint for Restless {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::RADIUS.set(), writes: Attribute::RADIUS.set(), ..Access::default() }
    }

    fn enforce(&self, _: &mut (), cx: &mut StepCx) -> bool {
        let turns = cx.particles.float(Attribute::RADIUS, 0);
        cx.particles.set(Attribute::RADIUS, 0, Cell::Float(turns + 1.0));
        true
    }
}

fn restless(passes: i64) -> s2_particle::ParticleFile {
    let two = || class(RESTLESS.name, vec![]);
    effect(vec![
        ("m_Emitters", arr(vec![burst(1.0)])),
        ("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(9.0)), init(Attribute::RADIUS, num(0.0))])),
        ("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![("m_nMaxConstraintPasses", int(passes))])])),
        ("m_Constraints", arr(vec![two(), two()])),
    ])
}

#[test]
fn constraints_that_never_settle_end_with_the_passes() {
    let turns = |passes| {
        let mut sim = play_class(&vec![("root", restless(passes))], &RESTLESS, Options::seeded(1));
        let mut radius = || {
            sim.step(FRAME);
            sim.particles().float(Attribute::RADIUS, 0)
        };
        let before = radius();
        radius() - before
    };
    assert_eq!([turns(1), turns(3), turns(16)], [2.0, 6.0, 32.0]);
    let refused = |passes: i64| vec![Reason::Field { field: format!("m_nMaxConstraintPasses = {passes}") }];
    assert_eq!([reasons(&restless(17)), reasons(&restless(1 << 30))], [refused(17), refused(1 << 30)]);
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
