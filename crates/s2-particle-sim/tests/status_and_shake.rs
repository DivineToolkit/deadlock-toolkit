//! `C_OP_RenderStatusEffectCitadel` and `C_OP_RenderScreenShake`: what they ask of the game.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::{DrawList, RendererSettings};
use s2_particle_sim::{Attribute, Cell, Reason, Sim};

fn drawn_by(count: f64, inits: Vec<Node>, renderer: Node) -> Sim {
    let members = vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(inits)), ("m_Renderers", arr(vec![renderer]))];
    sim(&effect(members), 1)
}

fn list(sim: &Sim) -> DrawList {
    let mut list = DrawList::default();
    sim.draw(&mut list);
    list
}

#[test]
fn a_status_effect_sets_the_materials_from_the_first_particle() {
    let start = class("C_INIT_StatusEffectCitadel", vec![("m_flSFXSelfIllumAmount", num(0.5)), ("m_flSFXNormalAmount", num(-1.0))]);
    let status = class("C_OP_RenderStatusEffectCitadel", vec![("m_pTextureDetail", res("a.vtex"))]);
    let settings = program(&effect(vec![("m_Renderers", arr(vec![status.clone()]))])).renderers().next().map(|(_, s)| s);
    let mut sim = drawn_by(1.0, vec![start], status);
    assert!(list(&sim).statuses[0].values.is_empty(), "nothing is there yet");
    sim.step(FRAME);
    let seen = list(&sim).statuses.remove(0);
    let value = |name: &str| seen.values.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
    assert_eq!(value("$SFXSelfIllumAmount"), Some(0.5));
    assert_eq!(value("$SFXNormalAmount"), None, "-1 leaves the material alone");
    match settings {
        Some(RendererSettings::Status(s)) => assert_eq!((s.detail.as_deref(), s.normal.as_deref()), (Some("a.vtex"), None)),
        other => panic!("{other:?}"),
    }
}

// 304DA0, 57B990: the parts of a vector are numbers of their own, and none is cut to a whole one.
#[test]
fn a_status_effect_leaves_out_only_what_is_minus_1() {
    let scroll = class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", nums(&[0.0, -1.0, 2.5]))]);
    let blend = init(Attribute::new(9).unwrap(), num(1.5));
    let mut sim = drawn_by(1.0, vec![scroll, blend], class("C_OP_RenderStatusEffectCitadel", vec![]));
    sim.step(FRAME);
    let values = list(&sim).statuses.remove(0).values;
    let value = |name: &str| values.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
    let scroll = ["X", "Y", "Z"].map(|part| value(&format!("$SFXDetailTextureScroll{part}")));
    assert_eq!(scroll, [Some(0.0), None, Some(2.5)]);
    assert_eq!(value("$SFXDetailBlendMode"), Some(1.5));
}

#[test]
fn sounds_and_physics_say_what_they_do_instead_of_drawing() {
    for name in ["C_OP_RenderSound", "C_OP_ClientPhysics"] {
        let e = effect(vec![("m_Renderers", arr(vec![class(name, vec![])]))]);
        assert!(matches!(reasons(&e)[..], [Reason::Unseen(_)]), "{name}");
        assert_eq!(program(&e).renderers().next().map(|(_, s)| s), Some(RendererSettings::Nothing));
    }
    let named = class("C_OP_ClientPhysics", vec![("m_strPhysicsType", s("debris"))]);
    let found = reasons(&effect(vec![("m_Renderers", arr(vec![named]))]));
    assert!(found.contains(&Reason::Field { field: "m_strPhysicsType".into() }), "{found:?}");
}

// 2FFE60, 308340
#[test]
fn sounds_and_physics_have_their_particles_numbered() {
    let stores = |renderer: Vec<Node>, a: Attribute| {
        let e = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(renderer))]);
        sim(&e, 1).particles().is_stored(a)
    };
    assert!(!stores(vec![], Attribute::ID));
    for name in ["C_OP_RenderSound", "C_OP_ClientPhysics"] {
        assert!(stores(vec![class(name, vec![])], Attribute::ID), "{name}");
    }
    assert!(stores(vec![class("C_OP_ClientPhysics", vec![])], Attribute::BOX_FLAGS));
}

// 1A2C0
#[test]
fn what_only_a_renderer_writes_is_not_set_at_birth() {
    let ids = |inits: Vec<Node>| {
        let mut sim = drawn_by(3.0, inits, class("C_OP_RenderSound", vec![]));
        sim.step(FRAME);
        (0..3).map(|i| sim.particles().get(Attribute::ID, i)).collect::<Vec<_>>()
    };
    assert_eq!(ids(vec![]), [Cell::Int(0); 3]);
    // A draw per particle reads the ids, so they are given out before.
    let drawn = obj(vec![("m_nType", s("PF_TYPE_RANDOM_UNIFORM")), ("m_nRandomMode", s("PF_RANDOM_MODE_CONSTANT"))]);
    let given = ids(vec![init(Attribute::RADIUS, drawn)]);
    assert!(given[0] != given[1] && given[1] != given[2], "{given:?}");
}

fn shakes(fields: Vec<(&str, Node)>, inits: Vec<Node>) -> Vec<Vec<u64>> {
    let mut sim = drawn_by(2.0, inits, class("C_OP_RenderScreenShake", fields));
    (0..4)
        .map(|_| {
            sim.step(FRAME);
            list(&sim).shakes[0].records.iter().map(|r| r.particle).collect()
        })
        .collect()
}

// 2FF2C0
#[test]
fn every_particle_shakes_the_screen_once() {
    let seen = shakes(vec![], vec![]);
    assert_eq!(seen.iter().flatten().count(), 2, "{seen:?}");
    let still = shakes(vec![("m_flAmplitudeScale", num(0.0))], vec![]);
    assert!(still.iter().all(Vec::is_empty), "{still:?}");
    // The engine keeps its mark there (`2FF200`).
    assert!(drawn_by(2.0, vec![], class("C_OP_RenderScreenShake", vec![])).particles().is_stored(Attribute::SCRATCH_FLOAT));
}

// 42630
#[test]
fn a_late_particle_shakes_a_step_after_its_birth() {
    let late = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(2.5 * f64::from(FRAME)))]);
    let shake = class("C_OP_RenderScreenShake", vec![]);
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![late])), ("m_Renderers", arr(vec![shake]))]), 1);
    let seen: Vec<_> = (0..8)
        .map(|_| {
            sim.step(FRAME);
            (sim.particles().len(), list(&sim).shakes[0].records.len())
        })
        .collect();
    let born = seen.iter().position(|s| s.0 == 1).unwrap();
    assert!(born > 0, "{seen:?}");
    assert_eq!((seen[born], seen[born + 1]), ((1, 0), (1, 1)), "{seen:?}");
}

// 2FF2C0: the mark is the attribute that many files take the amplitude from.
#[test]
fn a_particle_shakes_again_when_its_mark_is_overwritten() {
    let run = |start: f64, operators: Vec<Node>| {
        let e = effect(vec![
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Initializers", arr(vec![init(Attribute::SCRATCH_FLOAT, num(start))])),
            ("m_Operators", arr(operators)),
            ("m_Renderers", arr(vec![class("C_OP_RenderScreenShake", vec![("m_nAmplitudeField", int(18))])])),
        ]);
        let mut sim = sim(&e, 1);
        let seen = (0..5).map(|_| {
            sim.step(FRAME);
            list(&sim).shakes[0].records.iter().map(|r| r.amplitude).collect::<Vec<_>>()
        });
        seen.collect::<Vec<_>>().concat()
    };
    assert_eq!(run(15.0, vec![]).len(), 1);
    // What starts at 1 counts as one that has shaken.
    assert_eq!(run(1.0, vec![]), []);
    let again = class("C_OP_SetFloat", vec![("m_nOutputField", int(18)), ("m_InputValue", num(3.0))]);
    let seen = run(15.0, vec![again]);
    assert!(seen.len() > 2 && seen[1..].iter().all(|a| *a == seen[1]), "{seen:?}");
}

// 1A2C0
#[test]
fn what_an_operator_stores_is_set_at_birth_though_a_renderer_writes_it() {
    let shaken = |operators: Vec<Node>| {
        let at = |start: f64| class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(start))]);
        let e = effect(vec![
            ("m_Emitters", arr(vec![at(0.0), at(0.3)])),
            ("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(0.1))])),
            ("m_Operators", arr([vec![decay()], operators].concat())),
            ("m_Renderers", arr(vec![class("C_OP_RenderScreenShake", vec![])])),
        ]);
        let mut sim = sim(&e, 1);
        let seen = (0..30).map(|_| {
            sim.step(FRAME);
            assert!(sim.particles().len() < 2);
            list(&sim).shakes[0].records.len()
        });
        seen.sum::<usize>()
    };
    // The second one gets the place of the first, and its mark.
    assert_eq!(shaken(vec![]), 1);
    let stores = class("C_OP_LerpEndCapScalar", vec![("m_nFieldOutput", int(18)), ("m_flOutput", num(5.0))]);
    assert_eq!(shaken(vec![stores]), 2);
}

#[test]
fn a_status_and_a_shake_are_whole() {
    for name in ["C_OP_RenderStatusEffectCitadel", "C_OP_RenderScreenShake"] {
        assert_eq!(reasons(&effect(vec![("m_Renderers", arr(vec![class(name, vec![])]))])), [], "{name}");
    }
}
