//! Rules of the lights, and what ropes and models keep to themselves.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::{DrawList, OmniRecord};
use s2_particle_sim::{Attribute, ControlPoint, Sim};

fn renderer(node: Node, count: f64, inits: Vec<Node>) -> Sim {
    let file = effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(inits)), ("m_Renderers", arr(vec![node]))]);
    sim(&file, 1)
}

fn frame(sim: &mut Sim) -> DrawList {
    sim.step(FRAME);
    let mut list = DrawList::default();
    sim.draw(&mut list);
    list
}

fn omni(fields: Vec<(&str, Node)>, count: f64, inits: Vec<Node>) -> Vec<OmniRecord> {
    let list = frame(&mut renderer(class("C_OP_RenderOmni2Light", fields), count, inits));
    list.omni.into_iter().flat_map(|b| b.records).collect()
}

// 2F8710
#[test]
fn an_omni_light_needs_a_range_and_room() {
    assert_eq!(omni(vec![("m_flRange", num(0.0))], 1.0, vec![]), []);
    assert_eq!(omni(vec![], 40.0, vec![]).len(), 32);
    assert_eq!(omni(vec![("m_nMaxAllowed", int(2))], 5.0, vec![]).len(), 2);
}

// 2F9650: the outer cone is 1 degree at the least; lumens are spread over the middle of the two cones.
#[test]
fn an_omni_light_spreads_over_its_cones() {
    let cones = |inner: f64, outer: f64| omni(vec![("m_flInnerConeAngle", num(inner)), ("m_flOuterConeAngle", num(outer))], 1.0, vec![]);
    assert_eq!(cones(0.0, 0.5).iter().map(|r| r.cone).collect::<Vec<_>>(), [[0.0, 1.0]]);
    let per = (1.0 - (90.0_f32.to_radians().cos() + 60.0_f32.to_radians().cos()) * 0.5) * std::f32::consts::TAU * 0.007_957_747;
    let [light] = cones(60.0, 90.0).try_into().expect("one light");
    assert!((light.color[0] - 1000.0 / per).abs() < 0.1, "{light:?}");
}

// 2F9650: a tint goes to a byte without rounding.
#[test]
fn an_omni_light_cuts_its_colour_to_a_byte() {
    let tinted = |v: f64| omni(vec![], 1.0, vec![class("C_INIT_InitVec", vec![("m_nOutputField", int(6)), ("m_InputValue", nums(&[v; 3]))])])[0].color;
    assert_eq!(tinted(127.6 / 255.0), tinted(127.1 / 255.0));
    assert_ne!(tinted(127.6 / 255.0), tinted(128.1 / 255.0));
}

// 2F6450: what it had is gone when it comes back, even where the range is 0 and nothing new is made.
#[test]
fn a_renderer_that_is_off_keeps_no_light() {
    let part =
        |component: i64| obj(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nControlPoint", int(1)), ("m_nVectorComponent", int(component))]);
    let light = class("C_OP_RenderStandardLight", vec![("m_flOpStrength", part(0)), ("m_flRadiusMultiplier", part(1))]);
    let mut sim = renderer(light, 1.0, vec![]);
    let mut lit = |on: f32, range: f32| {
        sim.set_point(1, ControlPoint::at([on, range, 0.0]));
        frame(&mut sim).lights.iter().map(|b| b.records.len()).sum::<usize>()
    };
    assert_eq!(lit(1.0, 1.0), 1);
    assert_eq!(lit(1.0, 0.0), 1);
    assert_eq!(lit(0.0, 1.0), 0);
    assert_eq!(lit(1.0, 0.0), 0);
}

#[test]
fn a_rope_has_no_centre_offset() {
    let offset = |name| {
        let node = class(name, vec![("m_flCenterXOffset", num(1.0)), ("m_flCenterYOffset", num(2.0))]);
        let list = frame(&mut renderer(node, 3.0, vec![]));
        list.strips.first().map(|b| b.params.center_offset).or_else(|| list.sprites.first().map(|b| b.params.center_offset))
    };
    assert_eq!(offset("C_OP_RenderSprites"), Some([1.0, 2.0]));
    assert_eq!(offset("C_OP_RenderRopes"), Some([0.0; 2]));
}

// 49F60: the box of a particle that has died no longer counts, although a renderer that is off still keeps it.
#[test]
fn a_dead_particles_model_leaves_the_box() {
    let number = |from: f64, step: f64| {
        obj(vec![
            ("m_nType", s("PF_TYPE_PARTICLE_NUMBER")),
            ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
            ("m_flInput0", num(0.0)),
            ("m_flInput1", num(1.0)),
            ("m_flOutput0", num(from)),
            ("m_flOutput1", num(from + step)),
        ])
    };
    let x = obj(vec![
        ("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")),
        ("m_FloatComponentX", number(0.0, 100.0)),
        ("m_FloatComponentY", num(0.0)),
        ("m_FloatComponentZ", num(0.0)),
    ]);
    let place = class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", x)]);
    let models = arr(vec![obj(vec![("m_model", res("models/a.vmdl")), ("m_flRelativeProbabilityOfSpawn", num(1.0))])]);
    let on = obj(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nControlPoint", int(1)), ("m_nVectorComponent", int(0))]);
    // It reads the ids, without which no particle is told from another.
    let lamp = class("C_OP_RenderStandardLight", vec![]);
    let file = effect(vec![
        ("m_Emitters", arr(vec![burst(2.0)])),
        ("m_Initializers", arr(vec![place, init(Attribute::LIFETIME, number(0.05, 1.0))])),
        ("m_PreEmissionOperators", arr(vec![class("C_OP_SetControlPointToCenter", vec![("m_nCP1", int(3))])])),
        ("m_Operators", arr(vec![decay()])),
        ("m_Renderers", arr(vec![class("C_OP_RenderModels", vec![("m_ModelList", models), ("m_flOpStrength", on)]), lamp])),
    ]);
    let mut sim = sim(&file, 1);
    sim.set_model_box("models/a.vmdl", [[-1.0; 3], [1.0; 3]]);
    sim.set_point(1, ControlPoint::at([1.0, 0.0, 0.0]));
    frame(&mut sim);
    sim.set_point(1, ControlPoint::default());
    while sim.count() != 1 {
        frame(&mut sim);
    }
    // The point follows a frame after the box, which is of the frame before.
    (0..3).for_each(|_| _ = frame(&mut sim));
    let middle = sim.points().get(3).position[0];
    assert!((middle - 100.0).abs() < 2.0, "{middle}");
}
