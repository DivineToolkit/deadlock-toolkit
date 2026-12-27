//! `C_OP_RenderModels`: which model, where it stands, what it plays and how it looks.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::{DrawList, Meshes, ModelBatch, ModelSettings, RendererSettings};
use s2_particle_sim::model::ModelSequence;
use s2_particle_sim::{Attribute, ControlPoint, ModelShape, Reason, Sim, Stop};

fn listed(models: &[(&str, f64)]) -> Node {
    arr(models.iter().map(|(name, chance)| obj(vec![("m_model", res(name)), ("m_flRelativeProbabilityOfSpawn", num(*chance))])).collect())
}

/// This many particles of radius 2 at (10, 20, 30), drawn with these fields.
fn drawn_as(count: f64, mut fields: Vec<(&str, Node)>, inits: Vec<Node>) -> Sim {
    if fields.iter().all(|(name, _)| *name != "m_ModelList") {
        fields.push(("m_ModelList", listed(&[("models/a.vmdl", 1.0)])));
    }
    let mut all = vec![class("C_INIT_CreateWithinSphereTransform", vec![]), init(Attribute::RADIUS, num(2.0))];
    all.extend(inits);
    let e = effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(all)), ("m_Renderers", arr(vec![class("C_OP_RenderModels", fields)]))]);
    assert_eq!(reasons(&e), []);
    let mut sim = sim(&e, 1);
    sim.set_point(0, ControlPoint::at([10.0, 20.0, 30.0]));
    sim
}

fn frame(sim: &mut Sim) -> ModelBatch {
    sim.step(FRAME);
    let mut list = DrawList::default();
    sim.draw(&mut list);
    list.models.pop().unwrap_or_default()
}

fn one(fields: Vec<(&str, Node)>, inits: Vec<Node>) -> ModelBatch {
    frame(&mut drawn_as(1.0, fields, inits))
}

fn settings(sim: &Sim) -> ModelSettings {
    match sim.program().renderers().next() {
        Some((_, RendererSettings::Model(m))) => m,
        other => panic!("{other:?}"),
    }
}

fn close(transform: [[f32; 4]; 3], rows: [[f32; 4]; 3]) {
    let near = transform.as_flattened().iter().zip(rows.as_flattened()).all(|(a, b)| (a - b).abs() < 1e-4);
    assert!(near, "{transform:?} is not {rows:?}");
}

#[test]
fn a_model_stands_on_its_normal() {
    let up = one(vec![("m_bOrientZ", yes())], vec![]);
    close(up.records[0].transform, [[0.0, -2.0, 0.0, 10.0], [2.0, 0.0, 0.0, 20.0], [0.0, 0.0, 2.0, 30.0]]);
    let along = one(vec![], vec![]);
    close(along.records[0].transform, [[0.0, 2.0, 0.0, 10.0], [0.0, 0.0, 2.0, 20.0], [2.0, 0.0, 0.0, 30.0]]);
    let plain = one(vec![("m_bIgnoreNormal", yes()), ("m_vecLocalOffset", nums(&[1.0, 0.0, 0.0]))], vec![]);
    close(plain.records[0].transform, [[2.0, 0.0, 0.0, 12.0], [0.0, 2.0, 0.0, 20.0], [0.0, 0.0, 2.0, 30.0]]);
}

// 2E9C30, 2EB070
#[test]
fn what_models_draw_moves_the_system_with_or_without_a_size() {
    let places = |fields: Vec<(&str, Node)>, size: bool| {
        let fields = [fields, vec![("m_ModelList", listed(&[("models/a.vmdl", 1.0)]))]].concat();
        let wander = class("C_OP_SetFloat", vec![("m_nOutputField", int(Attribute::RADIUS.index() as i64)), ("m_InputValue", varying(1.0, 9.0))]);
        let e = effect(vec![
            ("m_Emitters", arr(vec![burst(6.0)])),
            ("m_Operators", arr(vec![wander])),
            ("m_Renderers", arr(vec![class("C_OP_RenderModels", fields)])),
        ]);
        assert_eq!(reasons(&e), []);
        let mut sim = sim(&e, 1);
        if size {
            sim.set_model_box("models/a.vmdl", [[-1.0; 3], [1.0; 3]]);
        }
        (0..4).for_each(|_| _ = sim.step(FRAME));
        (0..6).map(|i| sim.particles().float(Attribute::RADIUS, i)).collect::<Vec<_>>()
    };
    let plain = places(vec![], false);
    for field in ["m_flRadiusScale", "m_flAlphaScale", "m_flRollScale", "m_nSkin", "m_flAnimationRate", "m_flManualModelSelection", "m_flRenderFilter"] {
        let with = |size| places(vec![(field, varying(1.0, 2.0))], size);
        assert_eq!(with(false), with(true), "{field}");
        assert_ne!(with(false), plain, "{field}");
    }
    // One that is off reads nothing.
    let off = |field| places(vec![("m_flOpStrength", num(0.0)), (field, varying(1.0, 2.0))], false);
    assert_eq!(off("m_flRollScale"), plain);
    assert_eq!(off("m_nSkin"), plain);
}

#[test]
fn an_override_material_is_read_or_refused() {
    let with = |material| vec![("m_ModelList", listed(&[("models/a.vmdl", 1.0)])), ("m_hOverrideMaterial", material)];
    assert_eq!(settings(&drawn_as(1.0, vec![], vec![])).material, None);
    assert_eq!(settings(&drawn_as(1.0, with(res("materials/a.vmat")), vec![])).material.as_deref(), Some("materials/a.vmat"));
    let e = effect(vec![("m_Renderers", arr(vec![class("C_OP_RenderModels", with(num(5.0)))]))]);
    let found = reasons(&e);
    assert!(matches!(&found[..], [Reason::Unreadable(_)]), "{found:?}");
}

// 2E9C30, B1170
#[test]
fn fading_gives_no_turn() {
    let later = |alpha: f64| {
        let remap = class("C_OP_SetFloat", vec![("m_nOutputField", int(7)), ("m_InputValue", num(alpha)), ("m_flOpStartFadeInTime", num(0.05))]);
        vec![remap]
    };
    let play = |fields: Vec<(&str, Node)>, operators: Vec<Node>| {
        let mut fields = fields;
        fields.push(("m_ModelList", listed(&[("models/a.vmdl", 1.0)])));
        let renderers = arr(vec![class("C_OP_RenderModels", fields)]);
        let e = effect(vec![("m_Emitters", arr(vec![burst(2.0)])), ("m_Operators", arr(operators)), ("m_Renderers", renderers)]);
        let mut sim = sim(&e, 1);
        sim.set_model_sequences("models/a.vmdl", vec![ModelSequence::new("idle", [[0.0; 3]; 2])]);
        let last = (0..9).map(|_| frame(&mut sim)).last().unwrap_or_default();
        (last.in_turn, last.animated, last.records[0].color[3])
    };
    assert_eq!(play(vec![], vec![]), (false, false, 255));
    assert_eq!(play(vec![], later(0.5)), (false, false, 128));
    assert_eq!(play(vec![("m_flAlphaScale", num(0.5))], vec![]), (false, false, 128));
}

// 2E91F0, 2E8BC0
#[test]
fn a_turn_hangs_on_the_models_and_the_settings() {
    const B: &str = "models/b.vmdl";
    // [has a turn, plays sequences] of a renderer of two models, of which the second is as said.
    let turn = |fields: Vec<(&'static str, Node)>, moves: bool, translucent: bool| {
        let list = ("m_ModelList", listed(&[("models/a.vmdl", 1.0), (B, 1.0)]));
        let fields = [vec![list], fields].concat();
        let e = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![class("C_OP_RenderModels", fields)]))]);
        let mut sim = sim(&e, 1);
        if moves {
            sim.set_model_sequences(B, vec![ModelSequence::new("idle", [[0.0; 3]; 2])]);
        }
        sim.set_model_translucent(B, translucent);
        let batch = frame(&mut sim);
        [batch.in_turn, batch.animated]
    };
    let all = |fields: fn() -> Vec<(&'static str, Node)>| {
        [(false, false), (false, true), (true, false), (true, true)].map(|(moves, translucent)| turn(fields(), moves, translucent))
    };
    let (none, both, plays) = ([false; 2], [true; 2], [false, true]);
    assert_eq!(all(Vec::new), [none, none, none, both]);
    assert_eq!(all(|| vec![("m_bAnimated", yes())]), [none, none, plays, both]);
    assert_eq!(all(|| vec![("m_bForceDrawInterlevedWithSiblings", yes())]), [none, none, both, both]);
    // A control point that is to give the model counts as one with sequences, whatever is there.
    let point = || ("m_modelInput", obj(vec![("m_nType", s("PM_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(2))]));
    assert_eq!(turn(vec![point()], false, false), none);
    assert_eq!(turn(vec![point()], false, true), both);
    assert_eq!(turn(vec![point(), ("m_bAnimated", yes())], false, false), plays);
    // Kept apart, it never has one.
    let apart = || ("m_bDoNotDrawInParticlePass", yes());
    assert_eq!(turn(vec![apart(), ("m_bForceDrawInterlevedWithSiblings", yes())], true, true), none);
    // These have one without asking what the models are.
    for field in ["m_bOnlyRenderInEffectsBloomPass", "m_bOnlyRenderInEffectsWaterPass"] {
        assert_eq!(turn(vec![(field, yes())], false, false), both, "{field}");
        assert_eq!(turn(vec![(field, yes()), apart()], true, true), none, "{field}");
    }
    let watched = |field, value| turn(vec![("VisibilityInputs", obj(vec![(field, value)]))], false, false);
    assert_eq!([watched("m_nCPin", int(0)), watched("m_nCPin", int(-1))], [both, none]);
    assert_eq!([watched("m_flRadiusScaleFOVBase", num(60.0)), watched("m_flRadiusScaleFOVBase", num(0.0))], [both, none]);
    assert_eq!(watched("m_flCameraBias", num(5.0)), none);
}

#[test]
fn visibility_inputs_stay_reported() {
    let fields = vec![("VisibilityInputs", obj(vec![("m_nCPin", int(0))]))];
    let found = reasons(&effect(vec![("m_Renderers", arr(vec![class("C_OP_RenderModels", fields)]))]));
    assert!(matches!(&found[..], [Reason::Field { field }] if field == "VisibilityInputs"), "{found:?}");
}

// 2D9A40, 2E0130, 2E8BC0
#[test]
fn only_sprites_move_to_the_camera() {
    let of = |name| {
        let inputs = obj(vec![("m_flCameraBias", num(24.0)), ("m_flProxyRadius", num(8.0)), ("m_flAlphaScaleMin", num(0.5))]);
        let e = effect(vec![("m_Renderers", arr(vec![class(name, vec![("VisibilityInputs", inputs)])]))]);
        assert_eq!(reasons(&e), [], "{name}");
        program(&e).renderers().next().map(|(_, s)| s)
    };
    assert!(matches!(of("C_OP_RenderSprites"), Some(RendererSettings::Sprite(s)) if s.camera_bias == 24.0));
    for name in ["C_OP_RenderTrails", "C_OP_RenderRopes", "C_OP_RenderModels", "C_OP_RenderProjected"] {
        assert!(of(name).is_some(), "{name}");
    }
}

#[test]
fn cloth_moves_animated_models_only() {
    let of = |more: Vec<(&'static str, Node)>| {
        let fields = [vec![("m_bEnableClothSimulation", yes())], more].concat();
        reasons(&effect(vec![("m_Renderers", arr(vec![class("C_OP_RenderModels", fields)]))]))
    };
    assert_eq!(of(vec![]), []);
    assert_eq!(of(vec![("m_bAnimated", yes())]), [Reason::Field { field: "m_bEnableClothSimulation".into() }]);
}

#[test]
fn a_model_stops_being_translucent_when_told() {
    let mut sim = drawn_as(1.0, vec![], vec![]);
    sim.set_model_sequences("models/a.vmdl", vec![ModelSequence::new("idle", [[0.0; 3]; 2])]);
    let seen = [true, false].map(|is| {
        sim.set_model_translucent("models/a.vmdl", is);
        frame(&mut sim).in_turn
    });
    assert_eq!(seen, [true, false]);
}

#[test]
fn children_hear_which_models_are_translucent() {
    let models = class("C_OP_RenderModels", vec![("m_ModelList", listed(&[("models/a.vmdl", 1.0)]))]);
    let below = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![models]))]);
    let above = |name| effect(vec![("m_Children", arr(vec![obj(vec![("m_ChildRef", res(name))])]))]);
    let mut sim = play(&vec![("root", above("a")), ("a", above("b")), ("b", below)]);
    sim.set_model_sequences("models/a.vmdl", vec![ModelSequence::new("idle", [[0.0; 3]; 2])]);
    let seen = [true, false].map(|is| {
        sim.set_model_translucent("models/a.vmdl", is);
        sim.step(FRAME);
        let mut list = DrawList::default();
        sim.systems()[2].draw(&mut list);
        list.models[0].in_turn
    });
    assert_eq!(seen, [true, false]);
}

#[test]
fn the_scale_goes_before_or_after_the_turn() {
    let fields = |local: bool| {
        let mut all = vec![("m_bIgnoreNormal", yes()), ("m_bIgnoreRadius", yes()), ("m_vecComponentScale", nums(&[3.0, 1.0, 1.0]))];
        if local {
            all.push(("m_bLocalScale", yes()));
        }
        all
    };
    let quarter = || vec![init(Attribute::YAW, num(90.0))];
    close(one(fields(false), quarter()).records[0].transform, [[0.0, -3.0, 0.0, 10.0], [1.0, 0.0, 0.0, 20.0], [0.0, 0.0, 1.0, 30.0]]);
    close(one(fields(true), quarter()).records[0].transform, [[0.0, -1.0, 0.0, 10.0], [3.0, 0.0, 0.0, 20.0], [0.0, 0.0, 1.0, 30.0]]);
}

#[test]
fn a_point_scales_and_the_roll_is_scaled() {
    let fields = vec![("m_bIgnoreNormal", yes()), ("m_nModelScaleCP", int(3)), ("m_flRadiusScale", num(0.5)), ("m_flRollScale", num(0.5))];
    let mut sim = drawn_as(1.0, fields, vec![init(Attribute::ROTATION, num(180.0))]);
    sim.set_point(3, ControlPoint::at([1.0, 2.0, 0.0]));
    // A quarter turn about x, then the scale; nothing is flatter than the smallest step.
    close(frame(&mut sim).records[0].transform, [[1.0, 0.0, 0.0, 10.0], [0.0, 0.0, -2.0, 20.0], [0.0, 0.0, 0.0, 30.0]]);
}

#[test]
fn chance_picks_and_moves_the_counter() {
    let list = || vec![("m_ModelList", listed(&[("models/a.vmdl", 1.0), ("", 9.0), ("models/b.vmdl", 0.0), ("models/c.vmdl", 3.0)]))];
    let mut sim = drawn_as(400.0, list(), vec![]);
    let batch = frame(&mut sim);
    let count = |n: i32| batch.records.iter().filter(|r| r.model == n).count();
    assert_eq!(count(0) + count(3), 400);
    assert!((60..140).contains(&count(0)), "{}", count(0));
    // One number for each particle; the same models a frame later.
    let mut fixed = drawn_as(400.0, vec![("m_ModelList", listed(&[("models/a.vmdl", 1.0)])), ("m_flManualModelSelection", num(0.0))], vec![]);
    assert!(frame(&mut fixed).records.iter().all(|r| r.model == 0));
    assert_eq!(sim.random().queries() - fixed.random().queries(), 400);
    assert_eq!(batch.records.iter().map(|r| r.model).collect::<Vec<_>>(), frame(&mut sim).records.iter().map(|r| r.model).collect::<Vec<_>>());
    assert!(one(vec![("m_ModelList", listed(&[("models/a.vmdl", 0.0)]))], vec![]).records.is_empty());
}

#[test]
fn a_model_chosen_by_hand_is_chosen_in_each_frame() {
    let later = obj(vec![
        ("m_nType", s("PF_TYPE_COLLECTION_AGE")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_nInputMode", s("PF_INPUT_MODE_CLAMPED")),
        ("m_flInput0", num(0.05)),
        ("m_flInput1", num(0.051)),
        ("m_flOutput0", num(0.0)),
        ("m_flOutput1", num(1.0)),
    ]);
    let list = listed(&[("models/a.vmdl", 1.0), ("models/b.vmdl", 1.0)]);
    let mut sim = drawn_as(1.0, vec![("m_ModelList", list), ("m_flManualModelSelection", later)], vec![]);
    let seen: Vec<_> = (0..6).map(|_| frame(&mut sim).records[0].model).collect();
    assert_eq!((seen[0], seen[5]), (0, 1), "{seen:?}");
}

#[test]
fn a_particle_keeps_its_model_when_others_die() {
    let list = vec![("m_ModelList", listed(&[("models/a.vmdl", 1.0), ("models/b.vmdl", 1.0)]))];
    let mut all = vec![("m_Renderers", arr(vec![class("C_OP_RenderModels", list), class("C_OP_RenderSprites", vec![])]))];
    all.extend([
        ("m_Emitters", arr(vec![burst(40.0)])),
        ("m_Initializers", arr(vec![init(Attribute::LIFETIME, uniform(0.02, 0.5)), init(Attribute::SEQUENCE, uniform(0.0, 9000.0))])),
        ("m_Operators", arr(vec![decay()])),
    ]);
    let mut sim = unseeded(&effect(all), 1);
    let mut known = std::collections::HashMap::new();
    for _ in 0..25 {
        let batch = frame(&mut sim);
        for (i, r) in batch.records.iter().enumerate() {
            let id = sim.particles().float(Attribute::SEQUENCE, i).to_bits();
            assert_eq!(*known.entry(id).or_insert(r.model), r.model);
        }
    }
    assert!(sim.count() < 30);
}

#[test]
fn a_given_model_comes_first() {
    let fields = || vec![("m_modelInput", obj(vec![("m_nType", s("PM_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(2))]))];
    let mut sim = drawn_as(1.0, fields(), vec![]);
    assert_eq!(settings(&sim).point, Some(2));
    sim.set_model(2, Some(Arc::new(ModelShape::default())));
    assert_eq!(frame(&mut sim).records[0].model, -1);
    assert_eq!(frame(&mut drawn_as(1.0, fields(), vec![])).records[0].model, 0);
}

#[test]
fn it_plays_by_age_by_the_ending_or_by_hand() {
    let mut sim = drawn_as(1.0, vec![("m_bAnimated", yes()), ("m_bResetAnimOnStop", yes()), ("m_SequenceName", s("idle"))], vec![]);
    let known = settings(&sim);
    assert_eq!((known.animated, known.sequence.as_str(), known.shadows, known.replaces_all), (true, "idle", true, true));
    frame(&mut sim);
    let r = frame(&mut sim).records[0];
    assert!((r.time - 2.0 * FRAME).abs() < 1e-6 && r.rate == 30.0, "{r:?}");
    sim.stop(Stop { play_endcap: true, ..Stop::default() });
    let r = frame(&mut sim).records[0];
    assert_eq!(r.time, sim.time().endcap_age());

    let by_hand = vec![("m_bManualAnimFrame", yes()), ("m_nManualFrameField", int(18)), ("m_nAnimationField", int(19))];
    let r = one(by_hand, vec![init(Attribute::new(18).unwrap(), num(7.0))]).records[0];
    assert_eq!((r.time, r.rate, r.sequence), (7.0, 1.0, -1));
    let r = one(vec![("m_bScaleAnimationRate", yes())], vec![init(Attribute::TRAIL_LENGTH, num(0.5)), init(Attribute::SEQUENCE1, num(3.0))]).records[0];
    assert_eq!((r.rate, r.sequence), (15.0, 3));
}

#[test]
fn colours_blend_as_bytes() {
    let tint = || class("C_INIT_RandomColor", vec![("m_ColorMin", ints(&[200, 100, 50])), ("m_ColorMax", ints(&[200, 100, 50]))]);
    let color = |fields: Vec<(&str, Node)>| one(fields, vec![tint(), init(Attribute::ALPHA, num(0.5))]).records[0].color;
    assert_eq!(color(vec![]), [200, 100, 50, 128]);
    let blend = |kind: &str| color(vec![("m_vecColorScale", nums(&[0.5, 0.2, 1.0])), ("m_nColorBlendType", s(kind)), ("m_flAlphaScale", num(0.5))]);
    assert_eq!(blend("PARTICLE_COLOR_BLEND_MULTIPLY"), [100, 20, 50, 64]);
    assert_eq!(blend("PARTICLE_COLOR_BLEND_MULTIPLY2X"), [200, 40, 100, 64]);
    assert_eq!(blend("PARTICLE_COLOR_BLEND_ADD"), [255, 151, 255, 64]);
    assert_eq!(blend("PARTICLE_COLOR_BLEND_MAX"), [200, 100, 255, 64]);
    assert_eq!(color(vec![("m_bSuppressTint", yes())]), [255, 255, 255, 128]);
}

#[test]
fn parts_and_variables_are_the_particle_s() {
    let none = one(vec![], vec![]);
    assert_eq!((none.records[0].meshes, none.variables.len()), ([-1, -1], 0));
    let body = one(vec![], vec![init(Attribute::SEQUENCE, num(2.0))]);
    assert_eq!(body.records[0].meshes, [2, 1]);
    let masks = vec![("m_nSubModelFieldType", s("SUBMODEL_AS_MESHGROUP_MASK"))];
    let sim = drawn_as(1.0, masks.clone(), vec![]);
    assert_eq!(settings(&sim).meshes, Meshes::Mask);
    assert_eq!(one(masks, vec![init(Attribute::new(18).unwrap(), num(5.0))]).records[0].meshes[1], 5);

    let variable = |name: &str, field: i64, scale: f64| obj(vec![("m_strVariable", s(name)), ("m_nVariableField", int(field)), ("m_flScale", num(scale))]);
    let fields = vec![("m_MaterialVars", arr(vec![variable("$GLOW", 3, 2.0), variable("$PLACE", 0, 0.5)]))];
    let sim = drawn_as(1.0, fields.clone(), vec![]);
    assert_eq!(settings(&sim).variables, ["$GLOW", "$PLACE"]);
    assert_eq!(one(fields, vec![]).variables, [[4.0; 4], [5.0, 10.0, 15.0, 0.0]]);
}

#[test]
fn a_filter_hides() {
    let mut half = drawn_as(200.0, vec![("m_flRenderFilter", uniform(0.0, 2.0))], vec![]);
    assert!((60..140).contains(&frame(&mut half).records.len()));
}

/// A step evaluates every input in the engine's order, and what draws moves the system's own counter (`2E9C30`, `2EB070`).
#[test]
fn inputs_draw_from_the_system_in_every_step() {
    let any = || {
        obj(vec![
            ("m_nType", s("PF_TYPE_RANDOM_UNIFORM")),
            ("m_flRandomMin", num(1.0)),
            ("m_flRandomMax", num(2.0)),
            ("m_nRandomMode", s("PF_RANDOM_MODE_VARYING")),
        ])
    };
    let turn = || obj(vec![("m_nType", s("PVEC_TYPE_RANDOM_UNIFORM")), ("m_vRandomMin", nums(&[1.0; 3])), ("m_vRandomMax", nums(&[2.0; 3]))]);
    let taken = |particles: f64, field: &str, input: Node| {
        let play = |fields| {
            let mut sim = drawn_as(particles, fields, vec![]);
            sim.step(FRAME);
            let mut drawn = DrawList::default();
            sim.draw(&mut drawn);
            (sim.random().queries(), drawn.models.pop().unwrap_or_default().records)
        };
        play(vec![(field, input)]).0 - play(vec![]).0
    };
    // One for the system, or one for each four particles.
    assert_eq!(["m_flRadiusScale", "m_flAlphaScale", "m_flRollScale"].map(|f| taken(5.0, f, any())), [1; 3]);
    assert_eq!(["m_nSkin", "m_flAnimationRate", "m_flRenderFilter"].map(|f| taken(5.0, f, any())), [2; 3]);
    // Also asked at their birth.
    assert_eq!(taken(5.0, "m_flManualModelSelection", any()), 4);
    assert_eq!(["m_vecComponentScale", "m_vecLocalOffset", "m_vecLocalRotation"].map(|f| taken(5.0, f, turn())), [24; 3]);
    assert_eq!(taken(5.0, "m_vecColorScale", turn()), 12);
    // The strength is asked twice.
    assert_eq!(taken(5.0, "m_flOpStrength", any()), 2);
    // From 64 on in batches of 32, each of which reads on to the last particle.
    assert_eq!([63.0, 64.0].map(|n| taken(n, "m_nSkin", any())), [16, 16 + 8]);
    assert_eq!([63.0, 64.0].map(|n| taken(n, "m_flLightStyleTime", any())), [16, 32]);
}

#[test]
fn what_is_drawn_is_what_the_step_drew() {
    let any = obj(vec![
        ("m_nType", s("PF_TYPE_RANDOM_UNIFORM")),
        ("m_flRandomMin", num(0.0)),
        ("m_flRandomMax", num(1.0)),
        ("m_nRandomMode", s("PF_RANDOM_MODE_VARYING")),
    ]);
    let mut sim = drawn_as(1.0, vec![("m_bIgnoreNormal", yes()), ("m_flRadiusScale", any)], vec![]);
    let before = {
        sim.step(FRAME);
        sim.random().queries()
    };
    for k in 0..3 {
        let expected = sim.random().drawn(before - 1 + k) * 2.0;
        let mut list = DrawList::default();
        sim.draw(&mut list);
        assert_eq!(list.models[0].records[0].transform[0][0], expected);
        sim.step(FRAME);
    }
}

// 2EE000
#[test]
fn new_particles_have_the_model_chosen_for_all() {
    let any = obj(vec![
        ("m_nType", s("PF_TYPE_RANDOM_UNIFORM")),
        ("m_flRandomMin", num(0.0)),
        ("m_flRandomMax", num(0.5)),
        ("m_nRandomMode", s("PF_RANDOM_MODE_VARYING")),
    ]);
    let list = listed(&[("models/a.vmdl", 1.0)]);
    let by_hand = class("C_OP_RenderModels", vec![("m_ModelList", list), ("m_flManualModelSelection", any)]);
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(8.0), burst(1.0)])), ("m_Renderers", arr(vec![by_hand]))]), 1);
    sim.step(FRAME);
    // Eight, then all nine, then nine in the step.
    assert_eq!(sim.random().queries(), 2 + 3 + 3);
}
