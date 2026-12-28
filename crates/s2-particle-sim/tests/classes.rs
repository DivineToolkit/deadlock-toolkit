//! Classes in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::{BlendMode, DrawList, Factor, Orientation, RendererSettings, Sort, TextureFactors};
use s2_particle_sim::{Attribute, ControlPoint, Options, Reason, Reciprocal, Sim, Tables};
use std::sync::Arc;

fn run(members: Vec<(&str, Node)>, frames: usize) -> Sim {
    let mut sim = sim(&effect(members), 5);
    for _ in 0..frames {
        sim.step(FRAME);
    }
    sim
}

// 1052E0
#[test]
fn the_emitter_gives_what_it_may_and_loses_the_rest() {
    let count = |emitter: Vec<(&str, Node)>, frames| {
        run(vec![("m_nMaxParticles", int(10)), ("m_Emitters", arr(vec![class("C_OP_InstantaneousEmitter", emitter)]))], frames).count()
    };
    assert_eq!([1, 2, 5].map(|n| count(vec![("m_nParticlesToEmit", num(7.9))], n)), [7, 7, 7]);
    assert_eq!([1, 2].map(|n| count(vec![], n)), [10, 10]);
    assert_eq!([1, 2, 3, 4].map(|n| count(vec![("m_nParticlesToEmit", num(7.0)), ("m_nMaxEmittedPerFrame", int(3))], n)), [3, 6, 7, 7]);
    assert_eq!(count(vec![("m_nParticlesToEmit", num(9.0)), ("m_flOpStrength", num(0.5))], 3), 4);
    assert_eq!([1, 2].map(|n| count(vec![("m_nParticlesToEmit", num(2.0)), ("m_flStartTime", num(0.02))], n)), [0, 2]);
}

#[test]
fn particles_are_born_at_the_start_time() {
    let sim = run(vec![("m_Emitters", arr(vec![class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flStartTime", num(0.02))])]))], 2);
    assert_eq!(sim.floats(Attribute::CREATION_TIME), [0.02]);
}

#[test]
fn degrees_become_radians_and_whole_numbers_stay_whole() {
    let inits = vec![init(Attribute::ROTATION, num(180.0)), init(Attribute::new(45).unwrap(), num(3.9)), init(Attribute::SEQUENCE, num(2.5))];
    let sim = run(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", arr(inits))], 1);
    assert!((sim.floats(Attribute::ROTATION)[0] - std::f32::consts::PI).abs() < 1e-6);
    assert_eq!(sim.particles().int(Attribute::new(45).unwrap(), 0), 3);
    assert_eq!(sim.floats(Attribute::SEQUENCE), [2.5]);
}

// 1312F0
#[test]
fn a_sphere_takes_seven_draws_per_particle() {
    let sphere = class("C_INIT_CreateWithinSphereTransform", vec![("m_fRadiusMin", num(2.0)), ("m_fRadiusMax", num(4.0))]);
    let sim = run(vec![("m_Emitters", arr(vec![burst(50.0)])), ("m_Initializers", arr(vec![sphere]))], 1);
    assert_eq!(sim.random().queries(), 350);
    for i in 0..50 {
        let p = sim.particles().vector(Attribute::POSITION, i);
        let distance = p.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((1.999..=4.001).contains(&distance), "{distance}");
        assert_eq!(p, sim.particles().vector(Attribute::PREVIOUS_POSITION, i));
    }
}

// 131924
#[test]
fn a_sphere_without_width_is_a_point() {
    let sphere = class(
        "C_INIT_CreateWithinSphereTransform",
        vec![("m_fRadiusMin", num(5.0)), ("m_fRadiusMax", num(5.0)), ("m_vecDistanceBias", nums(&[0.0, 0.0, 0.0]))],
    );
    let sim = run(vec![("m_Emitters", arr(vec![burst(2.0)])), ("m_Initializers", arr(vec![sphere]))], 1);
    assert_eq!(sim.particles().vector(Attribute::POSITION, 1), [0.0; 3]);
}

// 131E82, 1C51F0
#[test]
fn a_speed_moves_particles_by_the_whole_first_step() {
    let down = |v: f64| nums(&[0.0, 0.0, v]);
    let sphere =
        class("C_INIT_CreateWithinSphereTransform", vec![("m_LocalCoordinateSystemSpeedMin", down(-100.0)), ("m_LocalCoordinateSystemSpeedMax", down(-100.0))]);
    let system =
        |operators: Vec<Node>| vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", arr(vec![sphere.clone()])), ("m_Operators", arr(operators))];
    let z = |sim: &Sim| sim.particles().vector(Attribute::POSITION, 0)[2];
    let still = run(system(vec![]), 1);
    assert_eq!((z(&still), still.particles().vector(Attribute::PREVIOUS_POSITION, 0)[2]), (0.0, 5.0));
    let falling = class("C_OP_BasicMovement", vec![]);
    for frames in [1, 2, 6] {
        let v = z(&run(system(vec![falling.clone()]), frames));
        assert!((v + 100.0 * FRAME * frames as f32).abs() < 1e-3, "{frames}: {v}");
    }
    let pulled = class("C_OP_BasicMovement", vec![("m_Gravity", down(-3600.0))]);
    let v = z(&run(system(vec![pulled]), 2));
    // One inch per step per step on top.
    assert!((v + 100.0 * FRAME * 2.0 + 3.0).abs() < 1e-3, "{v}");
}

#[test]
fn a_sphere_follows_its_control_point() {
    let sphere = |fields| class("C_INIT_CreateWithinSphereTransform", fields);
    let fields = vec![
        ("m_TransformInput", obj(vec![("m_nControlPoint", int(4))])),
        ("m_LocalCoordinateSystemSpeedMin", nums(&[10.0, 0.0, 0.0])),
        ("m_LocalCoordinateSystemSpeedMax", nums(&[10.0, 0.0, 0.0])),
    ];
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", arr(vec![sphere(fields)]))]), 5);
    assert!(sim.set_point(4, ControlPoint { position: [7.0, 8.0, 9.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }));
    assert!(!sim.set_point(64, ControlPoint::default()));
    sim.step(FRAME);
    assert_eq!(sim.particles().vector(Attribute::POSITION, 0), [7.0, 8.0, 9.0]);
    let before = sim.particles().vector(Attribute::PREVIOUS_POSITION, 0);
    // Forward is +Y, so the speed of 10 over 0.05 seconds is half an inch along it.
    assert!((before[0] - 7.0).abs() < 1e-5 && (before[1] - 7.5).abs() < 1e-5 && before[2] == 9.0, "{before:?}");
}

// 1D5600
#[test]
fn decay_kills_at_and_past_the_lifetime() {
    let system = |life: f64| vec![("m_flConstantLifespan", num(life)), ("m_Emitters", arr(vec![burst(3.0)])), ("m_Operators", arr(vec![decay()]))];
    let alive = |life, frames| run(system(life), frames).count();
    assert_eq!([alive(0.0, 1), alive(-1.0, 1), alive(1.0, 1), alive(1e9, 9)], [0, 0, 3, 3]);
    // Exactly one frame old.
    assert_eq!([alive(f64::from(FRAME), 1), alive(f64::from(FRAME) * 1.001, 1), alive(f64::from(FRAME) * 1.001, 2)], [0, 3, 0]);
}

#[test]
fn decay_fills_holes_with_the_last_or_keeps_the_order() {
    let lives_with = |extra: Vec<(&str, Node)>, renderers: Vec<Node>| {
        let emitter = |life: f64, k: i64| {
            let e = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_nEmitterIndex", int(k))]);
            let i = class("C_INIT_InitFloat", vec![("m_nOutputField", int(1)), ("m_InputValue", num(life)), ("m_nAssociatedEmitterIndex", int(k))]);
            (e, i)
        };
        let (emitters, inits) = [5.0, 0.001, 6.0, 7.0].iter().enumerate().map(|(k, l)| emitter(*l, k as i64)).unzip();
        let operators = arr(vec![class("C_OP_Decay", extra)]);
        run(vec![("m_Emitters", arr(emitters)), ("m_Initializers", arr(inits)), ("m_Operators", operators), ("m_Renderers", arr(renderers))], 1)
            .floats(Attribute::LIFETIME)
    };
    let lives = |extra| lives_with(extra, vec![]);
    assert_eq!(lives(vec![]), [5.0, 7.0, 6.0]);
    assert_eq!(lives(vec![("m_bForcePreserveParticleOrder", yes())]), [5.0, 6.0, 7.0]);
    // Some classes ask for the order by themselves.
    let sound = |off: Vec<(&str, Node)>| lives_with(vec![], vec![class("C_OP_RenderSound", off)]);
    assert_eq!([sound(vec![]), sound(vec![("m_bDisableOperator", yes())])], [[5.0, 6.0, 7.0], [5.0, 7.0, 6.0]]);
    // A dead rope point stays while one of its next two lives.
    assert_eq!(lives(vec![("m_bRopeDecay", yes())]).len(), 4);
}

#[test]
fn fading_starts_from_the_initial_alpha() {
    let fade = class("C_OP_FadeOutSimple", vec![("m_flFadeOutTime", num(1.0))]);
    let system = vec![
        ("m_flConstantLifespan", num(4.0 * f64::from(FRAME))),
        ("m_Emitters", arr(vec![burst(1.0)])),
        ("m_Initializers", arr(vec![init(Attribute::ALPHA, num(0.8))])),
        ("m_Operators", arr(vec![fade])),
    ];
    let alpha: Vec<f32> = (1..=5).map(|n| run(system.clone(), n).floats(Attribute::ALPHA)[0]).collect();
    for (a, expected) in alpha.iter().zip([0.675, 0.4, 0.125, 0.0, 0.0]) {
        assert!((a - expected).abs() < 1e-5, "{alpha:?}");
    }
}

#[test]
fn both_reciprocals_agree_to_a_thousandth() {
    let program = program(&impact_flash());
    let tables = Arc::new(Tables::substitute());
    let mut sims = [Reciprocal::Exact, Reciprocal::Approximate]
        .map(|reciprocal| Sim::new(program.clone(), tables.clone(), Options { reciprocal, ..Options::seeded(3) }).unwrap());
    for _ in 0..5 {
        let [a, b] = sims.each_mut().map(|s| {
            s.step(FRAME);
            s.floats(Attribute::RADIUS)[0]
        });
        assert!((a / b - 1.0).abs() < 1e-3 && a != b, "{a} {b}");
    }
}

// 2D4710
#[test]
fn the_flash_draws_one_sprite_with_its_settings() {
    let e = impact_flash();
    let program = program(&e);
    assert!(program.report().is_exact(), "{:?}", program.report());
    let settings: Vec<_> = program.renderers().collect();
    let (0, RendererSettings::Sprite(s)) = &settings[0] else { panic!("{settings:?}") };
    assert_eq!((s.blend, s.orientation, s.sort), (BlendMode::Add, Orientation::ScreenAligned, Sort::Nearest));
    assert_eq!((s.textures.len(), s.textures[0].name.as_deref(), s.textures[0].channels), (1, Some("materials/particle/flare.vtex"), 1));
    assert!(s.gamma_correct_colors && s.blend_frames && !s.disable_depth_test);

    let mut sim = sim(&e, 9);
    // Every function runs, but with this crate's own numbers.
    assert!(!sim.is_exact());
    let mut list = DrawList::default();
    sim.draw(&mut list);
    assert!(list.sprites[0].records.is_empty());
    sim.step(FRAME);
    sim.draw(&mut list);
    let batch = &list.sprites[0];
    let p = &batch.params;
    assert_eq!((list.sprites.len(), batch.renderer, batch.records.len()), (1, 0, 1));
    assert_eq!((p.self_illum, p.diffuse, p.overbright, p.add_self), (1.0, 0.0, 20.0, 1.0));
    assert_eq!((p.min_size, p.max_size, p.start_fade_size, p.end_fade_size), (0.0, 0.35, 0.1, 0.35));
    assert_eq!((batch.textures[0].blend, batch.textures[0].scale), (1.0, [1.0, 1.0]));
    assert!(!batch.lit);
    let r = batch.records[0];
    let c = sim.particles();
    assert_eq!((r.position, r.radius, r.roll), (c.vector(Attribute::POSITION, 0), c.float(Attribute::RADIUS, 0), c.float(Attribute::ROTATION, 0)));
    assert_eq!((r.age, r.color[3], r.normal), (FRAME, 255, [1.0; 3]));
    assert_eq!(r.random, Tables::substitute().random(ids(&sim)[0] + 9 + 235));
    let mut bytes = Vec::new();
    batch.write(&mut bytes);
    assert_eq!(bytes.len(), 76);
}

#[test]
fn renderer_scales_go_into_the_records() {
    let fields = vec![
        ("m_flRadiusScale", num(3.0)),
        ("m_flAlphaScale", num(0.5)),
        ("m_vecColorScale", nums(&[1.0, 0.5, 0.0])),
        ("m_nSequenceOverride", num(4.0)),
        ("m_nSortMethod", s("PARTICLE_SORTING_CREATION_TIME")),
    ];
    let sim = run(
        vec![
            ("m_ConstantColor", ints(&[99, 141, 255, 100])),
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Renderers", arr(vec![class("C_OP_RenderSprites", fields)])),
        ],
        1,
    );
    let mut list = DrawList::default();
    sim.draw(&mut list);
    let r = list.sprites[0].records[0];
    assert_eq!((r.radius, r.color, r.sequence, r.sequence1), (15.0, [99, 70, 0, 50], 4.0, 4.0));
    let batch = &mut list.sprites[0];
    let mapped = [vec![9, 8, 7, 6, 5], vec![9, 8, 7, 6, -5], vec![9, 8, 7]].map(|sheet| {
        batch.records[0].sequence = 4.0;
        batch.records[0].sequence1 = -1.0;
        batch.map_sequences(&sheet);
        [batch.records[0].sequence, batch.records[0].sequence1]
    });
    assert_eq!(mapped, [[5.0, 0.0], [0.0, 0.0], [0.0, 0.0]]);
}

// 2D5415
#[test]
fn raw_sequence_numbers_are_places_in_the_sheet() {
    let sprites = class("C_OP_RenderSprites", vec![("m_bSequenceNumbersAreRawSequenceIndices", yes())]);
    let inits = arr(vec![init(Attribute::SEQUENCE, num(2.0))]);
    let e = vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", inits), ("m_Renderers", arr(vec![sprites]))];
    assert_eq!(reasons(&effect(e.clone())), []);
    let mut list = DrawList::default();
    run(e, 1).draw(&mut list);
    let shown = [vec![9, 8, 7], vec![9, 8]].map(|sheet| {
        let mut batch = list.sprites[0].clone();
        batch.map_sequences(&sheet);
        batch.records[0].sequence
    });
    assert_eq!(shown, [2.0, 0.0]);
}

#[test]
fn a_renderer_that_is_gated_off_draws_nothing() {
    let sim = run(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![class("C_OP_RenderSprites", vec![("m_flOpStrength", num(0.0))])]))], 1);
    let mut list = DrawList::default();
    sim.draw(&mut list);
    assert!(list.sprites.is_empty());
}

// 2CD270
#[test]
fn a_gradient_takes_the_place_of_a_texture() {
    let stop = |at, rgb: &[i64]| obj(vec![("m_flPosition", num(at)), ("m_Color", ints(rgb))]);
    let layer = |on: bool| {
        let gradient = obj(vec![("m_Stops", arr(vec![stop(0.0, &[0, 0, 200]), stop(1.0, &[64, 0, 200])]))]);
        let mut fields = vec![("m_hTexture", res("a.vtex")), ("m_Gradient", gradient)];
        if on {
            fields.push(("m_bReplaceTextureWithGradient", yes()));
        }
        obj(fields)
    };
    let p = program(&effect(vec![("m_Renderers", arr(vec![class("C_OP_RenderSprites", vec![("m_vecTexturesInput", arr(vec![layer(true), layer(false)]))])]))]));
    assert!(p.report().is_exact(), "{:?}", p.report());
    let RendererSettings::Sprite(settings) = p.renderers().next().unwrap().1 else { panic!("no sprites") };
    let [with, without] = &settings.textures[..] else { panic!("two layers") };
    assert_eq!((&with.name, with.gradient.as_ref().unwrap()[32]), (&None, [32, 0, 200, 255]));
    assert_eq!((without.name.as_deref(), &without.gradient), (Some("a.vtex"), &None));
}

#[test]
fn what_a_class_cannot_do_is_named() {
    let field = |f: &str| Reason::Field { field: f.to_owned() };
    let one = |list, node| reasons(&effect(vec![(list, arr(vec![node]))]));
    assert_eq!(one("m_Initializers", init(Attribute::POSITION, num(1.0))), [field("m_nOutputField = XYZ")]);
    assert_eq!(one("m_Operators", class("C_OP_BasicMovement", vec![("m_bUseNewCode", yes())])), [field("m_bUseNewCode")]);
    assert_eq!(
        one(
            "m_Renderers",
            class(
                "C_OP_RenderSprites",
                vec![("m_bOnlyRenderInEffectsWaterPass", yes()), ("m_bOnlyRenderInEffecsGameOverlay", Node::new(s2_kv3::WireType::False, s2_kv3::Val::None))]
            )
        ),
        [field("m_bOnlyRenderInEffectsWaterPass")]
    );
    let layer = |kind| ("m_vecTexturesInput", arr(vec![obj(vec![("m_nTextureType", s(kind))])]));
    let sprites = |fields| one("m_Renderers", class("C_OP_RenderSprites", fields));
    // Sprites pass motion vectors on. For the others they count unless both scales are 0 (`2CCF49`, `2C6520`).
    let motion = || layer("SPRITECARD_TEXTURE_ANIMMOTIONVEC");
    let trails = |fields| one("m_Renderers", class("C_OP_RenderTrails", fields));
    let scales = |u, v| [("m_flMotionVectorScaleU", num(u)), ("m_flMotionVectorScaleV", num(v))];
    let kind = || [field("m_vecTexturesInput[0].m_nTextureType")];
    assert_eq!(sprites(vec![motion()]), []);
    assert_eq!(trails(vec![motion()]), kind());
    assert_eq!(trails([vec![motion()], scales(0.0, 1.0).to_vec()].concat()), kind());
    assert_eq!(trails([vec![motion()], scales(0.0, 0.0).to_vec()].concat()), []);
    assert_eq!(sprites(scales(2.0, 2.0).to_vec()), []);
    assert_eq!(sprites(vec![layer("SPRITECARD_TEXTURE_SPHERICAL_HARMONICS_A")]), [field("m_vecTexturesInput[0].m_nTextureType")]);
}

#[test]
fn settings_that_change_nothing_leave_no_remark() {
    let of = |name, fields| reasons(&effect(vec![("m_Renderers", arr(vec![class(name, fields)]))]));
    let field = |f: &str| Reason::Field { field: f.to_owned() };
    // 2D1AE0 and the programs of the shader.
    for f in ["m_bTintByFOW", "m_bTintByGlobalLight", "m_bMaxLuminanceBlendingSequence0", "m_bStencilTestExclude", "m_bWriteStencilOnDepthPass"] {
        assert_eq!(of("C_OP_RenderSprites", vec![(f, yes())]), [], "{f}");
    }
    assert_eq!(of("C_OP_RenderTrails", vec![("m_nFogType", s("PARTICLE_FOG_DISABLED"))]), []);
    assert_eq!(of("C_OP_RenderSprites", vec![("m_flFogAmount", varying(0.0, 1.0))]), [field("m_flFogAmount")]);
    // 2CFA80: with a name there is a test.
    let named = vec![("m_stencilTestID", s("hero")), ("m_bStencilTestExclude", yes())];
    assert_eq!(of("C_OP_RenderSprites", named), [field("m_stencilTestID")]);
    assert_eq!(of("C_OP_RenderRopes", vec![("m_bDrawAsOpaque", yes())]), []);
    let no = || Node::new(s2_kv3::WireType::False, s2_kv3::Val::None);
    assert_eq!(of("C_OP_RenderProjected", vec![("m_bProjectCharacter", yes()), ("m_bProjectWorld", no())]), []);
}

#[test]
fn the_original_model_matters_only_when_the_game_gives_one() {
    let of = |fields: Vec<(&'static str, Node)>| {
        let fields = [vec![("m_bOriginalModel", yes())], fields].concat();
        reasons(&effect(vec![("m_Renderers", arr(vec![class("C_OP_RenderModels", fields)]))]))
    };
    assert_eq!(of(vec![]), []);
    let given = obj(vec![("m_nType", s("PM_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(0))]);
    assert_eq!(of(vec![("m_modelInput", given)]), [Reason::Field { field: "m_bOriginalModel".into() }]);
}

// 2D1AE0
#[test]
fn the_depth_test_can_be_off_or_reversed() {
    let of = |name, fields: &[&'static str], blend| {
        let fields = fields.iter().map(|f| (*f, yes())).chain([("m_nOutputBlendMode", s(blend))]).collect();
        let p = program(&effect(vec![("m_Renderers", arr(vec![class(name, fields)]))]));
        assert!(p.report().is_exact(), "{:?}", p.report());
        let (_, settings) = p.renderers().next().unwrap();
        match settings {
            RendererSettings::Sprite(s) => (s.disable_depth_test, s.reverse_depth_test),
            RendererSettings::Strip(s) => (s.disable_depth_test, s.reverse_depth_test),
            other => panic!("{other:?}"),
        }
    };
    let (off, reversed, add) = ("m_bDisableZBuffering", "m_bReverseZBuffering", "PARTICLE_OUTPUT_BLEND_MODE_ADD");
    for name in ["C_OP_RenderSprites", "C_OP_RenderRopes", "C_OP_RenderTrails"] {
        assert_eq!(of(name, &[], add), (false, false));
        assert_eq!(of(name, &[reversed], add), (false, true));
        assert_eq!(of(name, &[off, reversed], add), (true, false));
        assert_eq!(of(name, &[off, reversed], "PARTICLE_OUTPUT_BLEND_MODE_LIGHTEN"), (false, false));
    }
}

// 2F9650
#[test]
fn a_light_in_fog_says_so() {
    let of = |name, field, value| reasons(&effect(vec![("m_Renderers", arr(vec![class(name, vec![(field, value)])]))]));
    assert!(matches!(of("C_OP_RenderOmni2Light", "m_bFog", yes())[..], [Reason::Unproven(_)]));
    assert!(matches!(of("C_OP_RenderStandardLight", "m_nFogLightingMode", int(2))[..], [Reason::Unproven(_)]));
}

// 2D22F0
#[test]
fn an_outline_and_soft_edges_are_passed_on() {
    let of = |fields: Vec<(&'static str, Node)>| {
        let p = program(&effect(vec![("m_Renderers", arr(vec![class("C_OP_RenderSprites", fields)]))]));
        assert!(p.report().is_exact(), "{:?}", p.report());
        let RendererSettings::Sprite(settings) = p.renderers().next().unwrap().1 else { panic!("no sprites") };
        (settings.outline.map(|o| (o.color, o.alpha, [o.start0, o.start1, o.end0, o.end1])), settings.soft_edges.map(|e| [e.start, e.end]))
    };
    let (outline, distance, soft) = (("m_bOutline", yes()), ("m_bDistanceAlpha", yes()), ("m_bSoftEdges", yes()));
    assert_eq!(of(vec![]), (None, None));
    assert_eq!(of(vec![outline.clone()]), (Some(([1.0; 3], 1.0, [0.5, 0.6, 0.7, 0.8])), None));
    let own = vec![
        outline.clone(),
        ("m_OutlineColor", ints(&[125, 0, 255])),
        ("m_nOutlineAlpha", int(51)),
        ("m_flOutlineStart0", num(0.125)),
        ("m_flOutlineStart1", num(0.25)),
        ("m_flOutlineEnd0", num(0.5)),
        ("m_flOutlineEnd1", num(0.75)),
    ];
    let (color, alpha, band) = of(own).0.unwrap();
    assert!((color[0] - 0.205).abs() < 1e-3 && color[1..] == [0.0, 1.0], "{color:?}");
    assert_eq!((alpha, band), (0.2, [0.125, 0.25, 0.5, 0.75]));
    assert_eq!(of(vec![distance.clone()]), (None, None));
    assert_eq!(of(vec![soft.clone()]), (None, None));
    assert_eq!(of(vec![distance.clone(), soft.clone()]), (None, Some([0.6, 0.5])));
    let cut = ("m_nPerParticleAlphaReference", s("SPRITECARD_TEXTURE_PP_SCALE_PARTICLE_AGE"));
    assert_eq!(of(vec![outline, distance, soft, cut]), (None, None));
}

// 2CD270, 2C88D0
#[test]
fn normals_are_no_layer() {
    let entry = |name: &str, kind: &str, more: Vec<(&str, Node)>| obj([vec![("m_hTexture", res(name)), ("m_nTextureType", s(kind))], more].concat());
    let normals = |name, more| entry(name, "SPRITECARD_TEXTURE_NORMALMAP", more);
    let off = || vec![("m_bEnabled", Node::new(s2_kv3::WireType::False, s2_kv3::Val::None))];
    let table = |scale| entry("table.vtex", "SPRITECARD_TEXTURE_1D_COLOR_LOOKUP", vec![("m_flTextureBlend", num(scale))]);
    let layers = vec![
        normals("off.vtex", off()),
        entry("base.vtex", "SPRITECARD_TEXTURE_DIFFUSE", vec![]),
        normals("n.vtex", vec![]),
        normals("m.vtex", vec![]),
        table(0.5),
    ];
    let fields = vec![("m_vecTexturesInput", arr(layers)), ("m_flBumpStrength", num(3.0))];
    let sim = run(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![class("C_OP_RenderSprites", fields)]))], 1);
    assert!(sim.program().report().is_exact(), "{:?}", sim.program().report());
    let RendererSettings::Sprite(settings) = sim.program().renderers().next().unwrap().1 else { panic!("no sprites") };
    let names: Vec<_> = settings.textures.iter().filter_map(|t| t.name.as_deref()).collect();
    assert_eq!((names, settings.crops), (vec!["base.vtex", "table.vtex"], true));
    assert_eq!(settings.normal_map.as_ref().map(|n| (n.texture.as_str(), n.strength)), Some(("n.vtex", 3.0)));
    let mut list = DrawList::default();
    sim.draw(&mut list);
    assert_eq!(list.sprites[0].textures.iter().map(|t| t.blend).collect::<Vec<_>>(), [1.0, 0.5]);
}

// 2C88D0, 2C6520
#[test]
fn only_kind_5_is_a_map_of_normals() {
    let entry = |name: &str, kind: &str| obj(vec![("m_hTexture", res(name)), ("m_nTextureType", s(kind))]);
    let layers = arr(vec![entry("v.vtex", "SPRITECARD_TEXTURE_ANIMMOTIONVEC"), entry("n.vtex", "SPRITECARD_TEXTURE_NORMALMAP")]);
    let sim = run(vec![("m_Renderers", arr(vec![class("C_OP_RenderSprites", vec![("m_vecTexturesInput", layers)])]))], 1);
    let RendererSettings::Sprite(settings) = sim.program().renderers().next().unwrap().1 else { panic!("no sprites") };
    let map = settings.normal_map.unwrap();
    assert_eq!((map.texture.as_str(), map.strength, settings.textures.len()), ("n.vtex", 1.0, 0));
}

// 2C8160, 2CB730
#[test]
fn motion_vectors_are_no_layer() {
    let entry = |name: &str, kind: &str, on: Vec<(&str, Node)>| obj([vec![("m_hTexture", res(name)), ("m_nTextureType", s(kind))], on].concat());
    let motion = |name, on| entry(name, "SPRITECARD_TEXTURE_ANIMMOTIONVEC", on);
    let of = |more: Vec<(&str, Node)>| {
        let off = vec![("m_bEnabled", Node::new(s2_kv3::WireType::False, s2_kv3::Val::None))];
        let layers = vec![
            motion("off.vtex", off),
            motion("", vec![]),
            entry("base.vtex", "SPRITECARD_TEXTURE_DIFFUSE", vec![]),
            motion("v.vtex", vec![]),
            motion("w.vtex", vec![]),
        ];
        let fields = [vec![("m_vecTexturesInput", arr(layers))], more].concat();
        let sim = run(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![class("C_OP_RenderSprites", fields)]))], 1);
        assert!(sim.program().report().is_exact(), "{:?}", sim.program().report());
        let RendererSettings::Sprite(settings) = sim.program().renderers().next().unwrap().1 else { panic!("no sprites") };
        let mut list = DrawList::default();
        sim.draw(&mut list);
        assert_eq!((settings.textures.len(), list.sprites[0].textures.len()), (1, 1));
        (settings.motion.map(|m| m.texture), list.sprites[0].params.motion_scale)
    };
    let v = Some("v.vtex".to_owned());
    assert_eq!(of(vec![]), (v.clone(), [1.0; 2]));
    let age = obj(vec![("m_nType", s("PF_TYPE_COLLECTION_AGE")), ("m_nMapType", s("PF_MAP_TYPE_MULT")), ("m_flMultFactor", num(0.0))]);
    assert_eq!(of(vec![("m_flMotionVectorScaleU", num(-2.0)), ("m_flMotionVectorScaleV", age)]), (v, [-2.0, 0.0]));
    assert_eq!(of(vec![("m_flMotionVectorScaleU", num(0.0)), ("m_flMotionVectorScaleV", num(0.0))]).0, None);
}

// 2CD270, 2C88D0
#[test]
fn normals_can_come_from_a_gradient() {
    let entry = |more: Vec<(&'static str, Node)>| obj([vec![("m_nTextureType", s("SPRITECARD_TEXTURE_NORMALMAP"))], more].concat());
    let stop = obj(vec![("m_flPosition", num(0.0)), ("m_Color", ints(&[122, 122, 255]))]);
    let gradient = vec![("m_bReplaceTextureWithGradient", yes()), ("m_Gradient", obj(vec![("m_Stops", arr(vec![stop]))]))];
    let named = |name| entry(vec![("m_hTexture", res(name))]);
    let first = |layers: Vec<Node>| {
        let p = program(&effect(vec![("m_Renderers", arr(vec![class("C_OP_RenderSprites", vec![("m_vecTexturesInput", arr(layers))])]))]));
        assert!(p.report().is_exact(), "{:?}", p.report());
        let RendererSettings::Sprite(s) = p.renderers().next().unwrap().1 else { panic!("no sprites") };
        assert!(s.textures.is_empty());
        s.normal_map.unwrap()
    };
    // One without a texture is passed over.
    let map = first(vec![named(""), entry(gradient.clone()), named("n.vtex")]);
    assert_eq!((map.texture.as_str(), map.gradient.as_deref()), ("", Some(&[[122, 122, 255, 255]; 64])));
    let map = first(vec![named("n.vtex"), entry(gradient)]);
    assert_eq!((map.texture.as_str(), map.gradient), ("n.vtex", None));
}

// 2CB730, 2C88D0, 2D1AE0
#[test]
fn what_bends_the_picture_behind_changes_with_time() {
    let amount = obj(vec![
        ("m_nType", s("PF_TYPE_COLLECTION_AGE")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_nInputMode", s("PF_INPUT_MODE_CLAMPED")),
        ("m_flInput0", num(0.0)),
        ("m_flInput1", num(1.0)),
        ("m_flOutput0", num(0.0)),
        ("m_flOutput1", num(2.0)),
    ]);
    let yes = || Node::new(s2_kv3::WireType::True, s2_kv3::Val::None);
    let blur = [("m_nRefractBlurRadius", int(10)), ("m_nRefractBlurType", s("BLURFILTER_BOX"))];
    let fields = [vec![("m_bRefract", yes()), ("m_bRefractSolid", yes()), ("m_flRefractAmount", amount)], blur.to_vec()].concat();
    for name in ["C_OP_RenderSprites", "C_OP_RenderTrails"] {
        let e = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![class(name, fields.clone())]))]);
        let mut sim = sim(&e, 1);
        assert!(sim.program().report().is_exact(), "{:?}", sim.program().report());
        let refraction = match sim.program().renderers().next().unwrap().1 {
            RendererSettings::Sprite(settings) => settings.refraction,
            RendererSettings::Strip(settings) => settings.refraction,
            _ => None,
        };
        assert_eq!(refraction.map(|r| (r.solid, r.blur_radius, r.blur_box)), Some((true, 10, true)));
        let mut drawn = || {
            sim.step(0.1);
            let mut list = DrawList::default();
            sim.draw(&mut list);
            let sprite = list.sprites.first().map(|b| (b.params.refract_amount, b.lit));
            (sim.time().current, sprite.or(list.strips.first().map(|b| (b.params.refract_amount, b.lit))).unwrap())
        };
        for _ in 0..3 {
            let (time, (amount, lit)) = drawn();
            assert!((amount - 2.0 * time).abs() < 1e-5 && !lit, "{name} {time} {amount} {lit}");
        }
    }
}

// 2C6520
#[test]
fn a_picture_is_bent_only_when_asked() {
    let entry = obj(vec![("m_hTexture", res("n.vtex")), ("m_nTextureType", s("SPRITECARD_TEXTURE_NORMALMAP"))]);
    let normals = || ("m_vecTexturesInput", arr(vec![entry.clone()]));
    let yes = || Node::new(s2_kv3::WireType::True, s2_kv3::Val::None);
    let of = |name, fields| {
        let e = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![class(name, fields)]))]);
        let mut sim = sim(&e, 1);
        sim.step(FRAME);
        let mut list = DrawList::default();
        sim.draw(&mut list);
        let bends = match sim.program().renderers().next().unwrap().1 {
            RendererSettings::Sprite(settings) => settings.refraction.is_some(),
            RendererSettings::Strip(settings) => settings.refraction.is_some(),
            _ => false,
        };
        let params = list.sprites.first().map(|b| b.params).or(list.strips.first().map(|b| b.params));
        (bends, params.map(|p| p.refract_amount), reasons(&e))
    };
    assert_eq!(of("C_OP_RenderSprites", vec![("m_bRefractSolid", yes()), normals()]), (false, Some(1.0), vec![]));
    assert_eq!(of("C_OP_RenderSprites", vec![("m_bRefract", yes())]), (true, Some(1.0), vec![]));
    assert_eq!(of("C_OP_RenderSprites", vec![("m_bRefract", yes()), normals()]), (false, Some(1.0), vec![]));
    assert_eq!(of("C_OP_RenderTrails", vec![("m_bRefract", yes()), normals()]), (true, Some(1.0), vec![]));
}

// 2C88D0, 2CB730
#[test]
fn a_sprite_says_what_each_particle_multiplies() {
    let controls = vec![
        ("m_nPerParticleBlend", s("SPRITECARD_TEXTURE_PP_SCALE_PARTICLE_AGE")),
        ("m_nPerParticleOffsetV", s("SPRITECARD_TEXTURE_PP_SCALE_ROLL")),
        ("m_nPerParticleDistortion", s("SPRITECARD_TEXTURE_PP_SCALE_SHADER_EXTRA_DATA1")),
    ];
    let sprites = |more: Vec<(&str, Node)>| {
        let layer = obj(vec![("m_TextureControls", obj(controls.clone()))]);
        let fields = [vec![("m_vecTexturesInput", arr(vec![layer]))], more].concat();
        let sim = run(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![class("C_OP_RenderSprites", fields)]))], 1);
        assert!(sim.program().report().is_exact(), "{:?}", sim.program().report());
        let mut list = DrawList::default();
        sim.draw(&mut list);
        let RendererSettings::Sprite(settings) = sim.program().renderers().next().unwrap().1 else { panic!("no sprites") };
        (settings, list.sprites[0].params.alpha_softness)
    };
    let (plain, _) = sprites(vec![("m_nPerParticleAlphaRefWindow", s("SPRITECARD_TEXTURE_PP_SCALE_ROLL"))]);
    let mut factors = TextureFactors::default();
    (factors.blend, factors.offset, factors.distortion) = (Factor(1), [Factor(0), Factor(7)], Factor(3));
    assert_eq!((plain.textures[0].factors, plain.alpha_reference), (factors, None));

    let (cut, softness) = sprites(vec![
        ("m_nPerParticleAlphaReference", s("SPRITECARD_TEXTURE_PP_SCALE_SHADER_EXTRA_DATA1")),
        ("m_nAlphaReferenceType", s("PARTICLE_ALPHA_REFERENCE_ALPHA_OPAQUE")),
        ("m_flAlphaReferenceSoftness", num(0.25)),
    ]);
    let a = cut.alpha_reference.unwrap();
    assert_eq!((a.reference, a.window, a.opaque_texture, a.opaque_particle, softness), (Factor(3), Factor(0), false, true, 0.25));
}

// 4821A
#[test]
fn operators_run_in_the_order_of_the_file() {
    let grow = |scale: f64| class("C_OP_InterpolateRadius", vec![("m_flStartScale", num(scale)), ("m_flEndScale", num(scale))]);
    let radius = |scales: &[f64]| {
        let operators = scales.iter().map(|s| grow(*s)).collect();
        run(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Operators", arr(operators))], 1).floats(Attribute::RADIUS)[0]
    };
    // Each starts from the initial radius, so the last one stays.
    assert_eq!([radius(&[2.0, 3.0]), radius(&[3.0, 2.0]), radius(&[4.0, 3.0, 2.0])], [15.0, 10.0, 10.0]);
}

// 1C51F0
#[test]
fn gravity_goes_by_the_force_scale() {
    let fall = |scale: f64| {
        let system = vec![
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Initializers", arr(vec![init(Attribute::FORCE_SCALE, num(scale))])),
            ("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![("m_Gravity", nums(&[0.0, 0.0, -3600.0]))])])),
        ];
        run(system, 2).particles().vector(Attribute::POSITION, 0)[2]
    };
    let whole = fall(1.0);
    assert!(whole < -1.0);
    assert!((fall(0.5) - whole * 0.5).abs() < 1e-4 && fall(0.0) == 0.0, "{whole}");
}

fn sphere_at(fields: Vec<(&str, Node)>, start: f64, per_frame: i64) -> Sim {
    let emitter =
        class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(2.0)), ("m_flStartTime", num(start)), ("m_nMaxEmittedPerFrame", int(per_frame))]);
    let e = effect(vec![("m_Emitters", arr(vec![emitter])), ("m_Initializers", arr(vec![class("C_INIT_CreateWithinSphereTransform", fields)]))]);
    let mut sim = sim(&e, 5);
    sim.step(0.05);
    sim.set_point(0, ControlPoint::at([10.0, 0.0, 0.0]));
    sim.step(0.05);
    sim
}

// 13195B, 131992
#[test]
fn a_sphere_lies_where_its_point_was_at_the_birth() {
    let x = |sim: &Sim, i| sim.particles().vector(Attribute::POSITION, i)[0];
    // Born in the middle of the second step; the point is read there too, so it counts twice.
    let sim = sphere_at(vec![], 0.075, 2);
    assert!((x(&sim, 0) - 2.5).abs() < 1e-4, "{}", x(&sim, 0));
    // The second one is made a step after its time and starts no earlier than that step.
    let sim = sphere_at(vec![], 0.0, 1);
    assert_eq!([x(&sim, 0), x(&sim, 1)], [0.0, 0.0]);
}

// 131840, 131A5E
#[test]
fn a_sphere_turns_with_its_point_when_it_is_local() {
    let turned = ControlPoint { position: [0.0; 3], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
    let along = |local: bool, abs: f64| {
        let mut fields = vec![
            ("m_fRadiusMin", num(2.0)),
            ("m_fRadiusMax", num(2.0)),
            ("m_vecDistanceBias", nums(&[1.0, 0.0, 0.0])),
            ("m_vecDistanceBiasAbs", nums(&[abs, 0.0, 0.0])),
        ];
        if local {
            fields.push(("m_bLocalCoords", yes()));
        }
        let e = effect(vec![("m_Emitters", arr(vec![burst(12.0)])), ("m_Initializers", arr(vec![class("C_INIT_CreateWithinSphereTransform", fields)]))]);
        let mut sim = sim(&e, 5);
        sim.set_point(0, turned);
        sim.step(FRAME);
        (0..12).map(|i| sim.particles().vector(Attribute::POSITION, i).map(|v| v.round() as i32)).collect::<Vec<_>>()
    };
    assert_eq!(along(false, 1.0), [[2, 0, 0]; 12]);
    assert_eq!(along(true, 1.0), [[0, 2, 0]; 12]);
    let both = along(false, 0.0);
    assert!(both.contains(&[2, 0, 0]) && both.contains(&[-2, 0, 0]), "{both:?}");
}

// 1D5600
#[test]
fn a_rope_point_stays_for_the_next_two() {
    let left = |lives: &[f64]| {
        let (emitters, inits) = lives
            .iter()
            .enumerate()
            .map(|(k, l)| {
                let e = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_nEmitterIndex", int(k as i64))]);
                let i = class("C_INIT_InitFloat", vec![("m_nOutputField", int(1)), ("m_InputValue", num(*l)), ("m_nAssociatedEmitterIndex", int(k as i64))]);
                (e, i)
            })
            .unzip();
        let rope = class("C_OP_Decay", vec![("m_bRopeDecay", yes()), ("m_bForcePreserveParticleOrder", yes())]);
        run(vec![("m_Emitters", arr(emitters)), ("m_Initializers", arr(inits)), ("m_Operators", arr(vec![rope]))], 1)
            .floats(Attribute::LIFETIME)
            .iter()
            .map(|l| (l * 1000.0).round())
            .collect::<Vec<_>>()
    };
    // 0.001 is dead after a frame. Only the first has three dead ones in a row.
    assert_eq!(left(&[0.001, 0.002, 0.003, 5.0, 6.0]), [2.0, 3.0, 5000.0, 6000.0]);
    // At the end the last point stands for those missing.
    assert_eq!(left(&[5.0, 0.001, 0.002]), [5000.0]);
}

// 144F50
#[test]
fn a_colour_takes_one_draw_per_particle() {
    let colour = class("C_INIT_RandomColor", vec![("m_ColorMin", ints(&[0, 0, 0])), ("m_ColorMax", ints(&[255, 255, 255]))]);
    let sim = run(vec![("m_Emitters", arr(vec![burst(3.0)])), ("m_Initializers", arr(vec![colour]))], 1);
    assert_eq!(sim.random().queries(), 3);
}

// 28DAE, 2D602D, 358FA0
#[test]
fn records_carry_the_pitch_and_the_normal_where_it_is_used() {
    let record = |orientation: &str| {
        let sprites = class("C_OP_RenderSprites", vec![("m_nOrientationType", s(orientation))]);
        let system = vec![
            ("m_ConstantNormal", nums(&[0.0, 1.0, 0.0])),
            ("m_Emitters", arr(vec![burst(1.0)])),
            ("m_Initializers", arr(vec![init(Attribute::YAW, num(180.0)), init(Attribute::PITCH, num(90.0))])),
            ("m_Renderers", arr(vec![sprites])),
        ];
        let mut list = DrawList::default();
        run(system, 1).draw(&mut list);
        list.sprites[0].records[0]
    };
    let flat = record("PARTICLE_ORIENTATION_SCREEN_ALIGNED");
    assert!((flat.yaw - std::f32::consts::PI).abs() < 1e-6 && (flat.pitch - std::f32::consts::FRAC_PI_2).abs() < 1e-6, "{flat:?}");
    assert_eq!(flat.normal, [1.0; 3]);
    let with = ["PARTICLE_ORIENTATION_ALIGN_TO_PARTICLE_NORMAL", "PARTICLE_ORIENTATION_SCREENALIGN_TO_PARTICLE_NORMAL"];
    assert_eq!(with.map(|o| record(o).normal), [[0.0, 1.0, 0.0]; 2]);
    assert_eq!(record("PARTICLE_ORIENTATION_FULL_3AXIS_ROTATION").normal, [1.0; 3]);
}

// 2CB730: a sprite takes light unless its diffuse part is 0; the shader of MOD2X has none, but for the one with normals.
#[test]
fn a_sprite_is_lit_unless_it_says_otherwise() {
    let lit = |members| {
        let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![class("C_OP_RenderSprites", members)]))]), 1);
        sim.step(0.1);
        let mut list = DrawList::default();
        sim.draw(&mut list);
        list.sprites[0].lit
    };
    assert!(lit(vec![]));
    assert!(!lit(vec![("m_flDiffuseAmount", num(0.0))]));
    let mod2x = || ("m_nOutputBlendMode", s("PARTICLE_OUTPUT_BLEND_MODE_MOD2X"));
    assert!(!lit(vec![mod2x()]));
    let normals = obj(vec![("m_hTexture", res("n.vtex")), ("m_nTextureType", s("SPRITECARD_TEXTURE_NORMALMAP"))]);
    let normals = || ("m_vecTexturesInput", arr(vec![normals.clone()]));
    assert!(lit(vec![mod2x(), normals()]));
    assert!(!lit(vec![mod2x(), normals(), ("m_flDiffuseAmount", num(0.0))]));
    let refract = || ("m_bRefract", Node::new(s2_kv3::WireType::True, s2_kv3::Val::None));
    assert!(!lit(vec![refract()]));
    assert!(lit(vec![refract(), normals()]));
}
