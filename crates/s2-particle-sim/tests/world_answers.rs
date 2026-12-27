//! Classes that ask the world for the wind, the camera, an object's scale or whether the system is seen.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::world::{Hit, Ray, View, World};
use s2_particle_sim::{Attribute, Reason, Sim};

#[derive(Debug, Default, Clone, Copy)]
struct Answers {
    wind: [f32; 3],
    in_volumes: [f32; 3],
    scale: f32,
    seen: bool,
    view: View,
}

impl World for Answers {
    fn trace(&self, _: &Ray) -> Option<Hit> {
        None
    }

    fn wind(&self, _: [f32; 3]) -> [f32; 3] {
        self.wind
    }

    fn wind_in_volumes(&self, _: [f32; 3]) -> [f32; 3] {
        self.in_volumes
    }

    fn object_scale(&self, point: i32) -> f32 {
        self.scale * point as f32
    }

    fn view(&self) -> View {
        self.view
    }

    fn is_in_sight(&self, _: [f32; 3], _: [f32; 3]) -> bool {
        self.seen
    }
}

fn within(mut members: Vec<(&str, Node)>, answers: Answers) -> Sim {
    members.push(("m_Emitters", arr(vec![burst(2.0)])));
    let mut sim = sim(&effect(members), 7);
    sim.set_world(Arc::new(answers));
    sim
}

/// How far a force moves a particle in four frames, in units of what a force of 1 along x does.
fn blown(force: Vec<(&str, Node)>, answers: Answers) -> [f32; 3] {
    let moved = |force: Node, answers| {
        let lists = vec![("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![])])), ("m_ForceGenerators", arr(vec![force]))];
        let mut sim = within(lists, answers);
        (0..4).for_each(|_| _ = sim.step(FRAME));
        sim.particles().vector(Attribute::POSITION, 0)
    };
    let one = moved(class("C_OP_ExternalWindForce", vec![("m_vecGravityForce", nums(&[1.0, 0.0, 0.0]))]), Answers::default())[0];
    moved(class("C_OP_ExternalWindForce", force), answers).map(|v| (v / one * 100.0).round() / 100.0)
}

// 114DE0, 1159F0
#[test]
fn the_wind_at_the_point_counts_twice() {
    let wind = Answers { wind: [3.0, 0.0, 0.0], in_volumes: [0.0, 5.0, 0.0], ..Answers::default() };
    assert_eq!(blown(vec![], wind), [6.0, 5.0, 0.0]);
    let up = |more: Vec<(&'static str, Node)>| [vec![("m_vecGravityForce", nums(&[0.0, 0.0, 60.0])), ("m_vecScale", nums(&[2.0; 3]))], more].concat();
    assert_eq!(blown(up(vec![]), wind), [12.0, 10.0, 120.0]);
    let still = ("m_bSampleWind", Node::new(s2_kv3::WireType::False, s2_kv3::Val::None));
    assert_eq!(blown(up(vec![still]), wind), [0.0, 0.0, 120.0]);
}

#[test]
fn water_and_sampled_gravity_are_named() {
    for field in ["m_bSampleWater", "m_bSampleGravity", "m_bUseBasicMovementGravity"] {
        let found = reasons(&effect(vec![("m_ForceGenerators", arr(vec![class("C_OP_ExternalWindForce", vec![(field, yes())])]))]));
        assert_eq!(found, [Reason::Field { field: field.to_owned() }]);
    }
}

// Client 186C880
#[test]
fn an_impulse_of_the_game_does_nothing() {
    let force = class("C_OP_ExternalGameImpulseForce", vec![("m_flForceScale", num(10.0))]);
    let file = effect(vec![("m_ForceGenerators", arr(vec![force.clone()]))]);
    assert_eq!(reasons(&file), []);
    let mut sim = within(vec![("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![])])), ("m_ForceGenerators", arr(vec![force]))], Answers::default());
    (0..4).for_each(|_| _ = sim.step(FRAME));
    assert_eq!(sim.particles().vector(Attribute::POSITION, 0), [0.0; 3]);
}

// 164340
#[test]
fn an_object_s_scale_becomes_the_radius_and_uses_up_a_number() {
    let next = init(Attribute::ALPHA, varying(0.0, 1.0));
    let of = |inits: Vec<Node>| {
        let mut sim = within(vec![("m_Initializers", arr(inits))], Answers { scale: 1.5, ..Answers::default() });
        sim.step(FRAME);
        (sim.particles().float(Attribute::RADIUS, 0), sim.particles().float(Attribute::ALPHA, 0), sim.random().queries())
    };
    let (_, _, without) = of(vec![next.clone()]);
    let (radius, _, with) = of(vec![class("C_INIT_RadiusFromCPObject", vec![("m_nControlPoint", int(2))]), next]);
    assert_eq!(radius, 3.0);
    assert!(with > without, "{with} {without}");
}

// 1D59E0
#[test]
fn only_what_is_out_of_sight_dies() {
    let left = |seen, after: f64| {
        let decay = class("C_OP_DecayOffscreen", vec![("m_flOffscreenTime", num(after))]);
        let lists = vec![("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(0.05))])), ("m_Operators", arr(vec![decay]))];
        let mut sim = within(lists, Answers { seen, ..Answers::default() });
        (0..12).map(|_| (sim.step(FRAME), sim.count()).1).collect::<Vec<_>>()
    };
    assert_eq!(left(true, 0.0), [2; 12]);
    let (at_once, later) = (left(false, 0.0), left(false, 0.1));
    let first = |all: &[usize]| all.iter().position(|n| *n == 0);
    assert!(first(&at_once) < first(&later) && first(&later).is_some(), "{at_once:?} {later:?}");
}

// 28FA30
#[test]
fn a_point_on_the_screen_has_an_angle() {
    let class =
        class("C_OP_ControlPointToRadialScreenSpace", vec![("m_nCPIn", int(1)), ("m_nCPOut", int(2)), ("m_nCPOutField", int(1)), ("m_nCPSSPosOut", int(3))]);
    let view = View { eye: [0.0, 0.0, 10.0], ..View::default() };
    let mut sim = within(vec![("m_PreEmissionOperators", arr(vec![class]))], Answers { view, ..Answers::default() });
    sim.place_point(1, [100.0, 0.0, 40.0]);
    sim.step(FRAME);
    let [angle, place] = [2, 3].map(|p| sim.points().get(p).position);
    assert!((angle[1] - std::f32::consts::FRAC_PI_2).abs() < 1e-6 && angle[0] == 0.0, "{angle:?}");
    assert!((place[1] - 10.0).abs() < 1e-5 && place[0].abs() < 1e-5, "{place:?}");
}
