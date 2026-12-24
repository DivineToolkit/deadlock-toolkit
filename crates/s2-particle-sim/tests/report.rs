//! What a program says about the parts it cannot run.

mod common;

use common::*;
use s2_particle_sim::{Attribute, Limits, Options, Program, Reason, Sim, SimError, State, Tables};
use std::sync::Arc;

#[test]
fn a_missing_class_does_not_stop_the_rest() {
    let e = effect(vec![("m_Emitters", arr(vec![class("C_OP_ContinuousEmitter", vec![]), burst(2.0)])), ("m_Operators", arr(vec![decay()]))]);
    let p = program_without(&e, "C_OP_ContinuousEmitter");
    let missing: Vec<_> = p.report().missing().map(|f| (f.path.to_string(), f.class.clone(), f.state.clone())).collect();
    assert_eq!(missing, [("m_Emitters[0]".to_owned(), "C_OP_ContinuousEmitter".to_owned(), State::Missing(Reason::Class))]);
    assert!(!p.report().is_exact());
    let mut sim = Sim::new(p, Arc::new(Tables::substitute()), Options::seeded(1)).unwrap();
    sim.step(FRAME);
    assert_eq!(sim.count(), 2);
}

#[test]
fn last_digits_are_named_beside_the_state() {
    let e = effect(vec![("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![]), decay()]))]);
    let p = program(&e);
    let named: Vec<_> = p.report().rounding().map(|f| (f.class.as_str(), f.rounding.len(), &f.state)).collect();
    assert_eq!(named, [("C_OP_BasicMovement", 1, &State::Implemented)]);
    assert!(p.report().is_exact());
}

#[test]
fn a_value_kind_is_named() {
    let count = obj(vec![("m_nType", s("PF_TYPE_SNAPSHOT_COUNT"))]);
    let e = effect(vec![("m_Initializers", arr(vec![class("C_INIT_InitFloat", vec![("m_InputValue", count.clone())])]))]);
    let kind = Reason::Kind { field: "m_InputValue".to_owned(), kind: "PF_TYPE_SNAPSHOT_COUNT".to_owned() };
    assert_eq!(reasons(&e), std::slice::from_ref(&kind));
    assert_eq!(kind.to_string(), "m_InputValue is a PF_TYPE_SNAPSHOT_COUNT, which is not evaluated");
    // A renderer goes on with the default.
    let e = effect(vec![("m_Renderers", arr(vec![class("C_OP_RenderSprites", vec![("m_flOverbrightFactor", count)])]))]);
    let p = program(&e);
    assert!(matches!(&p.report().functions[0].state, State::Approximate(r) if r.len() == 1));
    assert_eq!(p.renderers().count(), 1);
}

#[test]
fn an_unproven_kind_runs_and_is_named() {
    let invalid = obj(vec![("m_nType", s("PF_TYPE_INVALID"))]);
    let e = effect(vec![("m_Initializers", arr(vec![class("C_INIT_InitFloat", vec![("m_InputValue", invalid)])]))]);
    let why = Reason::UnprovenInput { field: "m_InputValue".to_owned(), why: "PF_TYPE_INVALID counts as 0" };
    assert_eq!(why.to_string(), "m_InputValue is not proven: PF_TYPE_INVALID counts as 0");
    assert_eq!(program(&e).report().functions[0].state, State::Approximate(vec![why]));
}

#[test]
fn classes_the_engine_drops_are_said_to_be() {
    let wrong_list = effect(vec![("m_Operators", arr(vec![class("C_INIT_InitFloat", vec![])]))]);
    assert_eq!(reasons(&wrong_list), [Reason::Dropped]);
    let p = program(&wrong_list);
    assert!(p.report().is_exact() && p.report().missing().count() == 0);
    let unknown = effect(vec![("m_Operators", arr(vec![class("C_OP_NoSuchThing", vec![])]))]);
    assert!(matches!(&reasons(&unknown)[..], [Reason::Unreadable(why)] if why.contains("C_OP_NoSuchThing")));
}

#[test]
fn a_disabled_function_does_not_count_against_the_system() {
    let e = effect(vec![("m_Operators", arr(vec![class("C_OP_VectorNoise", vec![("m_bDisableOperator", yes())])]))]);
    let p = program(&e);
    assert!(p.report().functions[0].disabled && p.report().is_exact());
    assert_eq!(p.report().missing().count(), 0);
}

#[test]
fn what_the_system_asks_for_is_named() {
    let child = obj(vec![("m_ChildRef", res("particles/child.vpcf"))]);
    let e = effect(vec![("m_Children", arr(vec![child])), ("m_hFallback", res("particles/less.vpcf"))]);
    // No function is missing, and still it is not all there.
    assert!(!program(&e).report().is_exact() && program(&e).report().missing().count() == 0);
    let names: Vec<String> = program(&e).report().system.iter().map(ToString::to_string).collect();
    assert_eq!(names, ["m_Children is set and not run", "m_hFallback is set and not run"]);
}

#[test]
fn a_limit_is_an_error() {
    let p = Arc::new(Program::build(&effect(vec![("m_nMaxParticles", int(500))])).unwrap());
    let mut limits = Limits::default();
    limits.max_particles = 499;
    let options = Options { limits, ..Options::default() };
    let e = Sim::new(p, Arc::new(Tables::substitute()), options).unwrap_err();
    assert!(matches!(e, SimError::TooManyParticles { wanted: 500, limit: 499 }));
}

#[test]
fn an_input_that_reads_what_nothing_stores_is_named() {
    let read = obj(vec![("m_nType", s("PF_TYPE_PARTICLE_FLOAT")), ("m_nScalarAttribute", int(Attribute::ALPHA.index() as i64))]);
    let with = |limit: i64, mut more: Vec<s2_kv3::Node>| {
        more.push(init(Attribute::RADIUS, read.clone()));
        reasons(&effect(vec![("m_nMaxParticles", int(limit)), ("m_Initializers", arr(more))]))
    };
    assert_eq!(with(25, vec![]), [Reason::Unstored(Attribute::ALPHA)]);
    // The default is long enough for this many.
    assert_eq!(with(24, vec![]), []);
    assert_eq!(with(25, vec![init(Attribute::ALPHA, num(0.5))]), []);
}
