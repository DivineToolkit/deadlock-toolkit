//! What blobs, light beams, turned sprites and the watching of a control point hand to the page.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::{BeamRecord, BlobBatch, DrawList, RendererSettings, SpriteRecord};
use s2_particle_sim::world::{Hit, Ray, View, World};
use s2_particle_sim::{Attribute, Sim};

/// Particles in a row, 10 apart along x.
fn row(count: i64, inits: Vec<Node>, operators: Vec<Node>, renderers: Vec<Node>) -> Sim {
    let places = (0..count).map(|i| obj(vec![("m_nControlPoint", int(9)), ("m_vOffset", nums(&[10.0 * i as f64, 0.0, 0.0]))])).collect();
    let inits = [vec![class("C_INIT_PointList", vec![("m_pointList", arr(places))])], inits].concat();
    sim(
        &effect(vec![
            ("m_Emitters", arr(vec![burst(count as f64)])),
            ("m_Initializers", arr(inits)),
            ("m_Operators", arr(operators)),
            ("m_Renderers", arr(renderers)),
        ]),
        3,
    )
}

fn list(sim: &Sim) -> DrawList {
    let mut list = DrawList::default();
    sim.draw(&mut list);
    list
}

fn blob(fields: Vec<(&'static str, Node)>, inits: Vec<Node>) -> BlobBatch {
    let mut fields = fields;
    if !fields.iter().any(|(name, _)| *name == "m_hMaterial") {
        fields.push(("m_hMaterial", res("a.vmat")));
    }
    let liquid = class("C_OP_RenderBlobs", fields);
    let mut sim = row(3, inits, vec![], vec![liquid]);
    sim.place_point(4, [2.0, 3.0, 0.5]);
    sim.step(FRAME);
    list(&sim).blobs.remove(0)
}

// 2E4720
#[test]
fn a_liquid_has_its_sizes_and_places() {
    let plain = blob(vec![], vec![]);
    assert_eq!([plain.cube, plain.cutoff, plain.radius], [1.0, 3.3, 1.3]);
    assert_eq!(plain.points, [[0.0; 3], [10.0, 0.0, 0.0], [20.0, 0.0, 0.0]]);
    let path = || vec![("m_cubeWidth", num(37.0)), ("m_cutoffRadius", num(88.0)), ("m_renderRadius", num(50.0))];
    let scaled = blob([path(), vec![("m_nScaleCP", int(4))]].concat(), vec![]);
    assert_eq!([scaled.cube, scaled.cutoff, scaled.radius], [74.0, 264.0, 25.0]);
    // The surface stays inside of what the particles reach.
    assert_eq!(blob(vec![("m_cutoffRadius", num(2.0)), ("m_renderRadius", num(5.0))], vec![]).radius, 2.0 * 0.999);
}

#[test]
fn a_liquid_without_a_size_or_a_material_is_not_drawn() {
    for none in [vec![("m_cutoffRadius", num(0.005))], vec![("m_renderRadius", num(0.0))], vec![("m_hMaterial", res(""))]] {
        assert!(blob(none, vec![]).points.is_empty());
    }
}

#[test]
fn a_liquid_s_material_goes_by_the_first_particle() {
    let var = |name, field: Attribute| obj(vec![("m_strVariable", s(name)), ("m_nVariableField", int(field.index() as i64)), ("m_flScale", num(2.0))]);
    let vars = arr(vec![var("$TINT", Attribute::POSITION), var("$OPACITY", Attribute::RADIUS)]);
    let inits = vec![init(Attribute::RADIUS, num(7.0))];
    assert_eq!(blob(vec![("m_MaterialVars", vars)], inits).variables, [[0.0; 4], [14.0; 4]]);
}

fn beams(count: i64, fields: Vec<(&'static str, Node)>) -> Vec<BeamRecord> {
    let mut sim = row(count, vec![], vec![], vec![class("C_OP_RenderLightBeam", fields)]);
    sim.step(FRAME);
    list(&sim).beams.remove(0).records
}

// 2FCEF0
#[test]
fn one_light_lies_along_all_particles() {
    let all = beams(5, vec![]);
    let [r] = &all[..] else { panic!("{all:?}") };
    assert!((r.center[0] - 20.0).abs() < 1e-4 && (r.half_length - 20.0).abs() < 1e-4, "{r:?}");
    assert_eq!((r.radius, r.range, r.cone), (1.0, 512.0, [180.0; 2]));
    assert!((r.fade - 460.8).abs() < 1e-3);
    // 40 inches of 1000 lumens a metre, for white particles.
    assert!(r.color.iter().all(|c| (c - 10160.0).abs() < 1.0), "{:?}", r.color);
    // +Y is turned along x.
    let [x, y, z, w] = r.rotation;
    let along = [2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x)];
    assert!((along[0].abs() - 1.0).abs() < 1e-5, "{along:?}");
}

#[test]
fn several_lights_share_the_particles_out() {
    let all = beams(6, vec![("m_flNumberOfLightsToCreate", num(3.0))]);
    assert_eq!(all.iter().map(|r| r.center[0].round() as i32).collect::<Vec<_>>(), [5, 25, 45]);
    assert_eq!(beams(6, vec![("m_flNumberOfLightsToCreate", num(3.0)), ("m_nMaxAllowed", int(2))]).len(), 2);
    assert!(beams(1, vec![]).is_empty(), "one particle has no way to lie along");
    assert!(beams(6, vec![("m_flRenderFilter", num(0.5))]).is_empty());
}

#[derive(Debug)]
struct Camera(View, f32);

impl World for Camera {
    fn trace(&self, _: &Ray) -> Option<Hit> {
        None
    }

    fn view(&self) -> View {
        self.0
    }

    fn visible_share(&self, _: [f32; 3], _: f32) -> f32 {
        self.1
    }
}

fn sprite(sim: &Sim) -> SpriteRecord {
    list(sim).sprites[0].records[0]
}

// 2E6CE0. That sprites show it a frame later is inferred.
#[test]
fn a_sprite_turns_the_way_it_moves_on_the_screen_a_frame_later_as_inferred() {
    let renderers = vec![class("C_OP_RenderSprites", vec![]), class("C_OP_RenderScreenVelocityRotate", vec![("m_flForwardDegrees", num(0.0))])];
    let mut sim = row(1, vec![], vec![class("C_OP_BasicMovement", vec![("m_Gravity", nums(&[0.0, 0.0, 900.0]))])], renderers);
    let rolls: Vec<f32> = (0..4)
        .map(|_| {
            sim.step(FRAME);
            // Drawing twice shows the same.
            assert_eq!(sprite(&sim).roll, sprite(&sim).roll);
            sprite(&sim).roll
        })
        .collect();
    assert_eq!(rolls[0], 0.0);
    // Up on the screen of a camera that looks along +X.
    assert!((rolls[3] - std::f32::consts::FRAC_PI_2).abs() < 1e-6, "{rolls:?}");
}

#[test]
fn what_only_turns_draws_nothing() {
    let file = effect(vec![("m_Renderers", arr(vec![class("C_OP_RenderScreenVelocityRotate", vec![("m_flRotateRateDegrees", num(90.0))])]))]);
    assert_eq!(program(&file).renderers().next().map(|(_, s)| s), Some(RendererSettings::Nothing));
}

// 2CA9C0, with the values of `assassinate_laser_src_glow`.
#[test]
fn a_sprite_goes_by_how_much_of_a_point_is_seen() {
    let shown = |share: f32, more: Vec<(&'static str, Node)>| {
        let fields = vec![
            ("m_nCPin", int(0)),
            ("m_flProxyRadius", num(2.25)),
            ("m_flAlphaScaleMax", num(10.0)),
            ("m_flRadiusScaleMin", num(0.5)),
            ("m_flRadiusScaleMax", num(1.25)),
        ];
        let sprites = class("C_OP_RenderSprites", vec![("VisibilityInputs", obj([fields, more].concat()))]);
        assert_eq!(reasons(&effect(vec![("m_Renderers", arr(vec![sprites.clone()]))])), []);
        let mut sim = row(1, vec![init(Attribute::ALPHA, num(0.05)), init(Attribute::RADIUS, num(8.0))], vec![], vec![sprites]);
        let view = View { eye: [-100.0, 0.0, 0.0], ..View::default() };
        sim.set_world(Arc::new(Camera(view, share)));
        sim.step(FRAME);
        let r = sprite(&sim);
        (r.color[3], r.radius)
    };
    assert_eq!([1.0, 0.5, 0.0, -1.0].map(|q| shown(q, vec![])), [(128, 10.0), (64, 7.0), (0, 4.0), (0, 4.0)]);
    // 100 away: half of the way from 50 to 150.
    let far = vec![("m_flDistanceInputMin", num(50.0)), ("m_flDistanceInputMax", num(150.0))];
    assert_eq!(shown(1.0, far), (64, 7.0));
    // The point looks along +X as the way to it does.
    let turned = |min: f64, max: f64| shown(1.0, vec![("m_flDotInputMin", num(min)), ("m_flDotInputMax", num(max))]);
    assert_eq!([turned(0.0, 2.0), turned(1.0, 2.0)], [(64, 7.0), (0, 4.0)]);
}
