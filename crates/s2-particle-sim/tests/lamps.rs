//! Particles that light the scene or lay materials on it.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::{falloff_curve, DrawList, LightKind, LightRecord, ProjectedRecord, RendererSettings};
use s2_particle_sim::Attribute;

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

#[test]
fn a_light_that_goes_makes_room_in_the_same_step() {
    // One at a time, each for three frames: the next is born in the step in which the last one dies.
    let stream = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(20.0))]);
    let one = class("C_OP_RenderStandardLight", vec![("m_nMaxAllowed", int(1))]);
    let all = shown(one, vec![init(Attribute::LIFETIME, num(0.05))], stream, vec![decay()], 30);
    let lit: Vec<_> = all.iter().map(|l| l.lights.first().map_or(0, |b| b.records.len())).collect();
    assert!(lit.iter().all(|n| *n <= 1) && lit.contains(&1), "{lit:?}");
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
