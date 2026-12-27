//! Particles that light the scene or lay materials on it.

mod common;

use common::*;
use s2_kv3::{Node, Val, WireType};
use s2_particle::typed;
use s2_particle_sim::draw::{falloff_curve, DrawList, LightKind, LightRecord, OmniRecord, ProjectedRecord, RendererSettings};
use s2_particle_sim::value::LightStyle;
use s2_particle_sim::{Attribute, Reason, Sim};

fn shown(renderer: Node, inits: Vec<Node>, emitter: Node, operators: Vec<Node>, frames: usize) -> Vec<DrawList> {
    let e = effect(vec![
        ("m_flConstantRadius", num(5.0)),
        ("m_Emitters", arr(vec![emitter])),
        ("m_Initializers", arr(inits)),
        ("m_Operators", arr(operators)),
        ("m_Renderers", arr(vec![renderer])),
    ]);
    let mut sim = sim(&e, 1);
    (0..frames)
        .map(|_| {
            sim.step(FRAME);
            let mut list = DrawList::default();
            sim.draw(&mut list);
            list
        })
        .collect()
}

fn lights(mut fields: Vec<(&str, Node)>, inits: Vec<Node>, count: f64) -> Vec<LightRecord> {
    fields.push(("m_flIntensity", num(2.0)));
    let mut all = shown(class("C_OP_RenderStandardLight", fields), inits, burst(count), vec![], 1);
    all.remove(0).lights.remove(0).records
}

fn at(x: f64, y: f64, z: f64) -> Node {
    class("C_INIT_CreateWithinBox", vec![("m_vecMin", nums(&[x, y, z])), ("m_vecMax", nums(&[x, y, z]))])
}

#[test]
fn a_light_reaches_to_a_thousandth() {
    let [light] = lights(vec![], vec![at(1.0, 2.0, 3.0)], 1.0).try_into().unwrap();
    assert_eq!((light.position, light.range, light.color), ([1.0, 2.0, 3.0], 40.0, [2.0; 3]));
    // 10000 * 2 / d^2 is 0.001 at 4472.
    let [far] = lights(vec![("m_flRadiusMultiplier", num(9000.0))], vec![], 1.0).try_into().unwrap();
    assert!((far.range - 20_000_000.0_f32.sqrt()).abs() < 0.01, "{}", far.range);
}

#[test]
fn a_rope_of_lights_points_at_the_next_one() {
    let fields = |closed| {
        let mut f = vec![("m_nLightType", s("PARTICLE_LIGHT_TYPE_CAPSULE")), ("m_nCapsuleLightBehavior", s("PARTICLE_LIGHT_BEHAVIOR_ROPE"))];
        if closed {
            f.push(("m_bClosedLoop", yes()));
        }
        f
    };
    let along = || class("C_INIT_CreateSequentialPath", vec![("m_flNumToAssign", num(3.0))]);
    for closed in [false, true] {
        let all = lights(fields(closed), vec![along()], 3.0);
        assert_eq!(all.len(), 3);
        // One unit long, however far the next one is.
        for r in &all {
            let way: f32 = r.to.iter().zip(r.position).map(|(a, b)| (a - b) * (a - b)).sum();
            assert!((way - 1.0).abs() < 1e-4, "{r:?}");
        }
    }
}

fn anywhere() -> Node {
    class("C_INIT_CreateWithinSphereTransform", vec![("m_fRadiusMax", num(50.0))])
}

fn any_colour() -> Node {
    class("C_INIT_RandomColor", vec![("m_ColorMin", ints(&[0, 0, 0])), ("m_ColorMax", ints(&[255, 255, 255]))])
}

fn places(all: &[DrawList]) -> Vec<Vec<[f32; 3]>> {
    all.iter().map(|l| l.lights.iter().flat_map(|b| b.records.iter().map(|r| r.position)).collect()).collect()
}

fn way(r: &LightRecord) -> [f32; 3] {
    std::array::from_fn(|k| r.to[k] - r.position[k])
}

fn near(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3), "{a:?} is not {b:?}");
}

#[test]
fn a_light_that_goes_out_makes_room_while_its_particle_lives() {
    // Bright for a tenth of a second. The youngest come first, or the old one would take its slot again.
    let out = obj(vec![
        ("m_nType", s("PF_TYPE_PARTICLE_AGE")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_nInputMode", s("PF_INPUT_MODE_CLAMPED")),
        ("m_flInput0", num(0.1)),
        ("m_flInput1", num(0.101)),
        ("m_flOutput0", num(1.0)),
        ("m_flOutput1", num(0.0)),
    ]);
    let fade = class("C_OP_SetFloat", vec![("m_nOutputField", int(7)), ("m_InputValue", out)]);
    let stream = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(20.0))]);
    let one = class("C_OP_RenderStandardLight", vec![("m_nMaxAllowed", int(1)), ("m_bReverseOrder", yes())]);
    let lit = places(&shown(one, vec![anywhere()], stream, vec![fade], 60));
    let mut known: Vec<_> = lit.into_iter().flatten().collect();
    known.dedup();
    assert!(known.len() > 4, "{known:?}");
}

#[test]
fn a_rope_of_lights_goes_either_way() {
    let rope = |reverse| {
        let mut f = vec![("m_nLightType", s("PARTICLE_LIGHT_TYPE_CAPSULE")), ("m_nCapsuleLightBehavior", s("PARTICLE_LIGHT_BEHAVIOR_ROPE"))];
        if reverse {
            f.push(("m_bReverseOrder", yes()));
        }
        lights(f, vec![anywhere(), any_colour()], 3.0)
    };
    let (there, back) = (rope(false), rope(true));
    assert!((0..3).all(|k| there[k].position == back[2 - k].position && there[k].color == back[2 - k].color));
    assert_ne!(there[0].color, there[1].color);
    for all in [there, back] {
        for w in all.windows(2) {
            let d: [f32; 3] = std::array::from_fn(|k| w[1].position[k] - w[0].position[k]);
            let length = d.iter().map(|v| v * v).sum::<f32>().sqrt();
            near(way(&w[0]), d.map(|v| v / length));
            assert_eq!(w[0].to_color, w[1].color);
        }
    }
}

#[test]
fn a_light_with_angles_looks_along_them() {
    let turned = || vec![at(1.0, 2.0, 3.0), init(Attribute::YAW, num(90.0))];
    let [spot] = lights(vec![("m_nLightType", s("PARTICLE_LIGHT_TYPE_SPOT"))], turned(), 1.0).try_into().unwrap();
    near(spot.to, [0.0, 1.0, 0.0]);
    let fields = vec![("m_nLightType", s("PARTICLE_LIGHT_TYPE_CAPSULE")), ("m_flCapsuleLength", num(7.0))];
    let [long] = lights(fields, turned(), 1.0).try_into().unwrap();
    near(long.to, [1.0, 9.0, 3.0]);
    let cone = class("C_OP_RenderStandardLight", vec![("m_flTheta", num(10.0)), ("m_flPhi", num(20.0))]);
    assert_eq!(shown(cone, vec![], burst(1.0), vec![], 1)[0].lights[0].params.cone, [10.0, 20.0]);
}

#[test]
fn a_light_trails_behind_its_particle() {
    // 60 units a second along x, so one in each frame.
    let trail = |more: Vec<(&'static str, Node)>, frames: usize| {
        let mut f = vec![("m_nLightType", s("PARTICLE_LIGHT_TYPE_CAPSULE")), ("m_nCapsuleLightBehavior", s("PARTICLE_LIGHT_BEHAVIOR_TRAILS"))];
        f.extend(more);
        let speed = || nums(&[60.0, 0.0, 0.0]);
        let fast = class("C_INIT_VelocityRandom", vec![("m_LocalCoordinateSystemSpeedMin", speed()), ("m_LocalCoordinateSystemSpeedMax", speed())]);
        let inits = vec![fast, init(Attribute::TRAIL_LENGTH, num(0.5))];
        let all = shown(class("C_OP_RenderStandardLight", f), inits, burst(1.0), vec![class("C_OP_BasicMovement", vec![])], frames);
        let to = way(&all[frames - 1].lights[0].records[0]);
        assert_eq!((to[1], to[2]), (0.0, 0.0));
        -to[0]
    };
    let is = |v: f32, expected: f32| assert!((v - expected).abs() < 0.01, "{v} is not {expected}");
    is(trail(vec![], 7), 30.0);
    is(trail(vec![("m_bIgnoreDT", yes()), ("m_flLengthScale", num(4.0))], 7), 2.0);
    is(trail(vec![("m_flMaxLength", num(12.0))], 7), 12.0);
    is(trail(vec![("m_flMinLength", num(40.0))], 7), 40.0);
    let growing = |frames| trail(vec![("m_flLengthFadeInTime", num(1.0))], frames);
    // Half a unit longer with each frame.
    is(growing(13) - growing(7), 3.0);
}

#[test]
fn a_light_that_goes_makes_room_for_the_next_step() {
    // One at a time, each for three frames: the next is born in the step in which the last one dies, and has to wait for one more.
    let stream = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(20.0))]);
    let one = class("C_OP_RenderStandardLight", vec![("m_nMaxAllowed", int(1))]);
    let lit = places(&shown(one, vec![anywhere(), init(Attribute::LIFETIME, num(0.05))], stream, vec![decay()], 30));
    assert!(lit.iter().all(|l| l.len() <= 1), "{lit:?}");
    let first = lit.iter().position(|l| !l.is_empty()).unwrap();
    assert!(lit[first..].windows(2).all(|w| !w.concat().is_empty()), "{lit:?}");
    let mut known = lit.concat();
    known.dedup();
    assert!((8..=10).contains(&known.len()), "{lit:?}");
    let many = shown(class("C_OP_RenderStandardLight", vec![("m_nMaxAllowed", int(4))]), vec![], burst(9.0), vec![], 2);
    assert_eq!(many[1].lights[0].records.len(), 4);
}

// 380A00
#[test]
fn a_new_falloff_is_bent_and_keeps_its_half() {
    let [c, l, q] = falloff_curve(50.0, 100.0);
    let at = |d: f32| c + l * d + q * d * d;
    assert!((at(50.0) - 2.0).abs() < 1e-5);
    assert!((at(100.0) / at(0.0) - 256.0).abs() < 0.1, "{}", at(100.0) / at(0.0));
    assert!(l >= -q - q);
    // Nothing to bend.
    assert!((falloff_curve(1.0, 300.0)[0] - 1.0).abs() < 1e-4);
}

fn omni(fields: Vec<(&str, Node)>, inits: Vec<Node>) -> Vec<OmniRecord> {
    let mut all = shown(class("C_OP_RenderOmni2Light", fields), inits, burst(1.0), vec![], 1);
    all.remove(0).omni.remove(0).records
}

#[test]
fn an_omni_light_spreads_its_lumens() {
    let [all_around] = omni(vec![], vec![at(1.0, 2.0, 3.0)]).try_into().unwrap();
    assert_eq!((all_around.position, all_around.range, all_around.cone), ([1.0, 2.0, 3.0], 512.0, [180.0; 2]));
    assert!((all_around.color[0] - 10000.0).abs() < 0.1 && (all_around.fade - 460.8).abs() < 1e-3, "{all_around:?}");
    // Half of all directions: twice as bright.
    let [half] = omni(vec![("m_flInnerConeAngle", num(120.0)), ("m_flOuterConeAngle", num(90.0))], vec![]).try_into().unwrap();
    assert!((half.color[0] - 20000.0).abs() < 0.1 && half.cone == [90.0; 2], "{half:?}");
    let [candelas] = omni(vec![("m_nBrightnessUnit", s("PARTICLE_LIGHT_UNIT_CANDELAS")), ("m_flBrightnessCandelas", num(1.0))], vec![]).try_into().unwrap();
    assert!((candelas.color[0] - 125.66371).abs() < 1e-3, "{candelas:?}");
}

// client 1813A9640
#[test]
fn an_omni_light_flickers_by_its_style() {
    let light = |fields| class("C_OP_RenderOmni2Light", fields);
    let of = |fields| effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Renderers", arr(vec![light(fields)]))]);
    let key = |x, y| typed::CurveKey { x, y, slope_in: 0.0, slope_out: 0.0 };
    let linear = || ("CURVE_TANGENT_LINEAR".to_owned(), "CURVE_TANGENT_LINEAR".to_owned());
    let curve = typed::Curve { keys: vec![key(0.0, 0.0), key(1.0, 1.0)], tangents: vec![linear(), linear()], domain_min: [0.0; 2], domain_max: [1.0; 2] };
    let shine = |sim: &Sim| {
        let mut list = DrawList::default();
        sim.draw(&mut list);
        list.omni[0].records[0].color[0]
    };
    let mut even = sim(&of(vec![]), 1);
    let mut late = sim(&of(vec![("m_strLightStyle", s("flicker_2")), ("m_flLightStyleTime", num(2.25))]), 1);
    let mut aged = sim(&of(vec![("m_strLightStyle", s("flicker_2"))]), 1);
    assert!(late.program().report().is_exact(), "{:?}", late.program().report());
    even.step(FRAME);
    late.step(FRAME);
    assert_eq!((late.remarks(), shine(&late)), (vec![Reason::LightStyle], shine(&even)));
    for sim in [&mut late, &mut aged] {
        sim.set_light_style("flicker_2", LightStyle::new(&curve, None).unwrap());
    }
    late.step(FRAME);
    assert_eq!((late.remarks(), shine(&late)), (vec![], shine(&even) * 0.25));
    // Left out, the time is the particle's age.
    let shares = [(); 3].map(|()| {
        aged.step(FRAME);
        shine(&aged) / shine(&even)
    });
    let ages = [shares[1] - shares[0], shares[2] - shares[1]];
    assert!(ages.iter().all(|d| (d - FRAME).abs() < 1e-5), "{shares:?}");
}

#[test]
fn an_omni_light_looks_at_its_target() {
    let target = obj(vec![("m_nType", s("PVEC_TYPE_LITERAL")), ("m_vLiteralValue", nums(&[1.0, 2.0, 13.0]))]);
    let fields = vec![("m_nOrientationType", s("PARTICLE_OMNI2_LIGHT_ORIENTATION_TARGET")), ("m_vTarget", target)];
    let [light] = omni(fields, vec![at(1.0, 2.0, 3.0)]).try_into().unwrap();
    assert_eq!((light.direction, light.radius), ([0.0, 0.0, 1.0], 0.0));
    let [ball] = omni(vec![("m_nLightType", s("PARTICLE_OMNI2_LIGHT_TYPE_SPHERE")), ("m_flLuminaireRadius", num(4.0))], vec![]).try_into().unwrap();
    assert_eq!((ball.direction, ball.radius), ([1.0, 0.0, 0.0], 4.0));
}

/// From one value to nothing after a tenth of a second.
fn to_nothing(from: f64) -> Node {
    obj(vec![
        ("m_nType", s("PF_TYPE_COLLECTION_AGE")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_nInputMode", s("PF_INPUT_MODE_CLAMPED")),
        ("m_flInput0", num(0.05)),
        ("m_flInput1", num(0.1)),
        ("m_flOutput0", num(from)),
        ("m_flOutput1", num(0.0)),
    ])
}

#[test]
fn a_light_that_can_not_be_made_leaves_the_old_one() {
    let fast =
        || class("C_INIT_VelocityRandom", vec![("m_LocalCoordinateSystemSpeedMin", nums(&[90.0; 3])), ("m_LocalCoordinateSystemSpeedMax", nums(&[90.0; 3]))]);
    let moving = || vec![class("C_OP_BasicMovement", vec![])];
    let standard = class("C_OP_RenderStandardLight", vec![("m_flRadiusMultiplier", to_nothing(8.0))]);
    let all = shown(standard, vec![fast()], burst(3.0), moving(), 12);
    assert_eq!(all[11].lights[0].records.len(), 3);
    assert_eq!(all[11].lights, all[9].lights);
    assert_ne!(all[1].lights, all[0].lights);
    let omni = class("C_OP_RenderOmni2Light", vec![("m_flInnerConeAngle", num(0.0)), ("m_flOuterConeAngle", to_nothing(80.0))]);
    let all = shown(omni, vec![fast()], burst(3.0), moving(), 12);
    assert_eq!(all[11].omni[0].records.len(), 3);
    assert_eq!(all[11].omni, all[9].omni);
    assert_ne!(all[1].omni, all[0].omni);
}

#[test]
fn what_a_light_does_not_heed_is_reported() {
    for name in ["C_OP_RenderOmni2Light", "C_OP_RenderStandardLight"] {
        let of = |field: &str, value| reasons(&effect(vec![("m_Renderers", arr(vec![class(name, vec![(field, value)])]))]));
        let reported = |field: &str| vec![Reason::Field { field: field.to_owned() }];
        assert_eq!(of("m_flBounceScale", num(1.0)), []);
        assert_eq!(of("m_flBounceScale", num(0.5)), reported("m_flBounceScale"));
        assert_eq!(of("m_flBounceScale", uniform(1.0, 1.0)), reported("m_flBounceScale"));
        assert_eq!(of("m_bIgnoreParticleLightsDisabled", yes()), reported("m_bIgnoreParticleLightsDisabled"));
    }
    let flat = class("C_OP_RenderOmni2Light", vec![("m_bSphericalCookie", Node::new(WireType::False, Val::None))]);
    assert_eq!(reasons(&effect(vec![("m_Renderers", arr(vec![flat]))])), [Reason::Field { field: "m_bSphericalCookie".into() }]);
}

#[test]
fn a_deferred_light_is_no_light() {
    let all = shown(class("C_OP_RenderDeferredLight", vec![]), vec![], burst(3.0), vec![], 2);
    assert!(all.iter().all(|l| l.lights.iter().all(|b| b.records.is_empty())));
}

// The engine evaluates it in every step, and what it draws is missing from then on.
#[test]
fn a_renderer_draws_from_the_random_numbers_of_its_system() {
    let lit = |strength: Option<Node>| {
        let fields = strength.map(|v| ("m_flOpStrength", v)).into_iter().collect();
        let stream = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(60.0))]);
        places(&shown(class("C_OP_RenderStandardLight", fields), vec![anywhere()], stream, vec![], 6)).remove(5)
    };
    let (still, drawn) = (lit(None), lit(Some(varying(0.5, 1.0))));
    assert_eq!(still.len(), drawn.len());
    assert_ne!(still, drawn);
}

fn laid(mut fields: Vec<(&str, Node)>, inits: Vec<Node>) -> (Vec<ProjectedRecord>, Vec<[f32; 4]>) {
    let material = |m: Node| obj(vec![("m_hMaterial", m)]);
    fields.push(("m_vecProjectedMaterials", arr(vec![material(res("materials/a.vmat")), material(s("")), material(res("materials/c.vmat"))])));
    let mut all = shown(class("C_OP_RenderProjected", fields), inits, burst(1.0), vec![], 1);
    let batch = all.remove(0).projected.remove(0);
    (batch.records, batch.variables)
}

#[test]
fn a_material_lies_on_the_ground() {
    let (all, _) = laid(vec![("m_flMaterialSelection", num(7.9))], vec![at(1.0, 2.0, 3.0)]);
    let [r] = all.try_into().unwrap();
    // The last one there is, ten units wide and deep.
    assert_eq!((r.material, r.color), (2, [255; 4]));
    assert_eq!(r.transform.map(|row| row[3]), [1.0, 2.0, 3.0]);
    let side = |c: usize| r.transform.iter().map(|row| row[c] * row[c]).sum::<f32>().sqrt();
    assert!((0..3).all(|c| (side(c) - 10.0).abs() < 1e-4), "{r:?}");
    assert!((r.transform[2][2].abs() - 10.0).abs() < 1e-4);
}

#[test]
fn a_material_needs_a_size_and_a_file() {
    assert!(laid(vec![("m_flRadiusScale", num(-1.0))], vec![]).0.is_empty());
    assert!(laid(vec![("m_flMaterialSelection", num(1.0))], vec![]).0.is_empty());
}

#[test]
fn a_material_reads_its_particle() {
    let variable = |name, field: i64, scale| obj(vec![("m_strVariable", s(name)), ("m_nVariableField", int(field)), ("m_flScale", num(scale))]);
    let (all, values) = laid(vec![("m_MaterialVars", arr(vec![variable("$A", 3, 2.0), variable("$B", 0, 0.5)]))], vec![at(1.0, 2.0, 3.0)]);
    assert_eq!((all.len(), values), (1, vec![[10.0; 4], [0.5, 1.0, 1.5, 0.0]]));
}

#[test]
fn a_page_learns_the_kind_before_it_draws() {
    let fx = class("C_OP_RenderStandardLight", vec![("m_nLightType", s("PARTICLE_LIGHT_TYPE_FX")), ("m_bCastShadows", yes())]);
    let p = program(&effect(vec![("m_Renderers", arr(vec![fx]))]));
    let Some((0, RendererSettings::Light(light))) = p.renderers().next() else { panic!("no light") };
    assert_eq!((light.kind, light.diffuse, light.specular, light.shadows), (LightKind::Fx, true, false, false));
}

#[test]
fn a_page_learns_of_a_sphere() {
    let ball = class("C_OP_RenderOmni2Light", vec![("m_nLightType", s("PARTICLE_OMNI2_LIGHT_TYPE_SPHERE")), ("m_bCastShadows", yes())]);
    let p = program(&effect(vec![("m_Renderers", arr(vec![ball]))]));
    let Some((0, RendererSettings::Omni(ball))) = p.renderers().next() else { panic!("no light") };
    assert!(ball.sphere && ball.shadows);
}
