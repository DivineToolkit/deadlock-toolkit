//! `C_OP_RenderCables`: the tube, its caps, its colours and its texture.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::{CableBatch, CableSettings, DrawList, RendererSettings};
use s2_particle_sim::{Attribute, ControlPoint, Sim};

/// `step` times the particle's number.
fn number(step: f64) -> Node {
    obj(vec![
        ("m_nType", s("PF_TYPE_PARTICLE_NUMBER")),
        ("m_nMapType", s("PF_MAP_TYPE_REMAP")),
        ("m_flInput0", num(0.0)),
        ("m_flInput1", num(32.0)),
        ("m_flOutput0", num(0.0)),
        ("m_flOutput1", num(32.0 * step)),
    ])
}

/// Particles of radius 2 in a row along x.
fn row(count: f64, fields: Vec<(&str, Node)>) -> Sim {
    let place = obj(vec![
        ("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")),
        ("m_FloatComponentX", number(10.0)),
        ("m_FloatComponentY", num(0.0)),
        ("m_FloatComponentZ", num(0.0)),
    ]);
    let e = effect(vec![
        ("m_Emitters", arr(vec![burst(count)])),
        (
            "m_Initializers",
            arr(vec![
                class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", place)]),
                init(Attribute::RADIUS, num(2.0)),
                init(Attribute::ALPHA, number(0.25)),
            ]),
        ),
        ("m_Renderers", arr(vec![class("C_OP_RenderCables", fields)])),
    ]);
    assert_eq!(reasons(&e), []);
    sim(&e, 1)
}

fn frame(sim: &mut Sim) -> CableBatch {
    sim.step(FRAME);
    let mut list = DrawList::default();
    sim.draw(&mut list);
    list.cables.pop().unwrap_or_default()
}

fn settings(sim: &Sim) -> CableSettings {
    match sim.program().renderers().next() {
        Some((_, RendererSettings::Cable(c))) => c,
        other => panic!("{other:?}"),
    }
}

fn places(sim: &Sim) -> Vec<[f32; 3]> {
    (0..sim.particles().len()).map(|i| sim.particles().vector(Attribute::POSITION, i)).collect()
}

#[test]
fn a_tube_goes_through_the_particles() {
    let mut sim = row(4.0, vec![("m_flRadiusScale", num(1.5))]);
    let batch = frame(&mut sim);
    let at = places(&sim);
    assert_eq!(batch.records.len(), 3);
    for (i, r) in batch.records.iter().enumerate() {
        assert_eq!(r.points.map(|p| p.position), [at[i.saturating_sub(1)], at[i], at[i + 1], at[(i + 2).min(3)]]);
        assert_eq!(r.points.map(|p| p.radius), [3.0; 4]);
        assert_eq!(r.v, [i as f32, i as f32 + 1.0]);
        // The side of a straight cable stays, across it.
        assert!(r.normals.iter().all(|n| n[0].abs() < 1e-3 && (n[2] + 1.0).abs() < 1e-3), "{:?}", r.normals);
    }
    let alpha = |i| (sim.particles().float(Attribute::ALPHA, i) * 255.0) as u8;
    let seen: Vec<_> = batch.records.iter().map(|r| r.colors.map(|c| c[3])).collect();
    // The last segment has no next one to end in the colour of.
    assert_eq!(seen, [[alpha(0), alpha(1)], [alpha(1), alpha(2)], [alpha(2); 2]]);
    let mut bytes = Vec::new();
    batch.write(&mut bytes);
    assert_eq!(bytes.len(), 3 * 148);
}

#[test]
fn caps_close_both_ends() {
    let caps = vec![("m_bDrawCableCaps", yes()), ("m_flCapRoundness", num(0.5)), ("m_flCapOffsetAmount", num(3.0))];
    let mut sim = row(3.0, caps);
    let batch = frame(&mut sim);
    let at = places(&sim);
    assert_eq!(batch.records.iter().map(|r| r.v[0]).collect::<Vec<_>>(), [0.0, 0.0, 1.0, 3.0]);
    let shape = |n: usize, from: f32| batch.records[n].points.map(|p| [p.position[0] - from, p.radius]);
    let close = |a: [[f32; 2]; 4], b: [[f32; 2]; 4]| assert!(a.as_flattened().iter().zip(b.as_flattened()).all(|(a, b)| (a - b).abs() < 1e-3), "{a:?} {b:?}");
    // The offset is at most 2.
    close(shape(0, at[0][0]), [[-0.01, -3.0], [-4.0, 0.0], [0.0, 2.0], [4.0, 0.0]]);
    close(shape(3, at[2][0]), [[-4.0, 0.0], [0.0, 2.0], [4.0, 0.0], [0.01, -3.0]]);
    // With a cap after it the last segment ends in the last particle's colour.
    assert_eq!(batch.records[2].colors[1], batch.records[3].colors[0]);
}

#[test]
fn the_side_turns_with_the_cable() {
    let (batch, at) = {
        let corner = obj(vec![
            ("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")),
            ("m_FloatComponentX", number(10.0)),
            ("m_FloatComponentY", num(0.0)),
            ("m_FloatComponentZ", obj(vec![("m_nType", s("PF_TYPE_RANDOM_UNIFORM")), ("m_flRandomMin", num(-30.0)), ("m_flRandomMax", num(30.0))])),
        ]);
        let e = effect(vec![
            ("m_Emitters", arr(vec![burst(12.0)])),
            ("m_Initializers", arr(vec![class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", corner)])])),
            ("m_Renderers", arr(vec![class("C_OP_RenderCables", vec![])])),
        ]);
        let mut sim = sim(&e, 3);
        (frame(&mut sim), places(&sim))
    };
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut last = batch.records[0].normals[0];
    for (i, r) in batch.records.iter().enumerate() {
        let way: [f32; 3] = std::array::from_fn(|k| at[i + 1][k] - at[i][k]);
        let [a, b] = r.normals;
        assert_eq!(a, last);
        assert!(dot(a, way).abs() < 1e-2 * dot(way, way).sqrt(), "{a:?} {way:?}");
        assert!((dot(a, a) - 1.0).abs() < 1e-3);
        last = b;
    }
    let end = batch.records.last().unwrap().normals;
    assert_eq!(end[0], end[1]);
}

#[test]
fn texture_light_and_material_come_from_the_file() {
    let light = obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(4))]);
    let mut sim = row(
        3.0,
        vec![
            ("m_hMaterial", res("materials/cable.vmat")),
            ("m_nTextureRepetitionMode", s("TEXTURE_REPETITION_PATH")),
            ("m_flTextureRepeatsPerSegment", num(5.0)),
            ("m_flTextureRepeatsCircumference", num(3.0)),
            ("m_flColorMapOffsetU", num(2.25)),
            ("m_flNormalMapOffsetV", num(-1.5)),
            ("m_nRoundness", int(2)),
            ("m_nForceRoundnessFixed", yes()),
            ("m_nMaxTesselation", int(500)),
            ("m_LightingTransform", light),
            ("m_MaterialFloatVars", arr(vec![obj(vec![("m_strVariable", s("glow")), ("m_flInput", num(0.5))])])),
            ("m_MaterialVecVars", arr(vec![obj(vec![("m_strVariable", s("way")), ("m_vecInput", nums(&[1.0, 2.0, 3.0]))])])),
        ],
    );
    sim.set_point(4, ControlPoint::at([7.0, 8.0, 9.0]));
    let batch = frame(&mut sim);
    assert_eq!(batch.params.repeats, [3.0, 2.5]);
    assert_eq!([batch.params.color_offset, batch.params.normal_offset], [[0.25, 0.0], [0.0, -0.5]]);
    assert_eq!(batch.light, Some([7.0, 8.0, 9.0]));
    assert_eq!((batch.floats, batch.vectors), (vec![0.5], vec![[1.0, 2.0, 3.0]]));
    let own = settings(&sim);
    assert_eq!((own.material.as_deref(), own.sides, own.steps), (Some("materials/cable.vmat"), Some(12), [1, 128]));
    assert_eq!((own.floats, own.vectors), (vec!["glow".to_owned()], vec!["way".to_owned()]));
}

#[test]
fn one_particle_or_no_width_is_no_cable() {
    assert!(frame(&mut row(1.0, vec![])).records.is_empty());
    assert!(frame(&mut row(3.0, vec![("m_flRadiusScale", num(0.0))])).records.is_empty());
    assert!(frame(&mut row(3.0, vec![("m_flAlphaScale", num(0.0))])).records.is_empty());
}
