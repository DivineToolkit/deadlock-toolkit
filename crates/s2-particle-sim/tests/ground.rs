//! The classes that look for ground, over the flat ground every simulation starts with and in other worlds.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use s2_kv3::Node;
use s2_particle_sim::world::{Empty, FlatGround, Group, Hit, Ray, TraceSet};
use s2_particle_sim::{Attribute, Sim, World};

/// Answers every line in the same way and keeps what it was asked.
#[derive(Debug)]
struct Fixed(Option<Hit>, Mutex<Vec<Ray>>);

impl Fixed {
    fn new(hit: Option<Hit>) -> Arc<Fixed> {
        Arc::new(Fixed(hit, Mutex::new(Vec::new())))
    }

    fn rays(&self) -> Vec<Ray> {
        self.1.lock().map(|r| r.clone()).unwrap_or_default()
    }
}

impl World for Fixed {
    fn trace(&self, ray: &Ray) -> Option<Hit> {
        self.1.lock().ok()?.push(*ray);
        self.0
    }
}

const SLOPE: Hit = Hit { fraction: 0.5, position: [10.0, 20.0, 50.0], normal: [0.6, 0.0, 0.8], start_solid: false, is_world: true };

fn over(world: Arc<dyn World>, z: f32, inits: Vec<Node>, operators: Vec<Node>) -> Sim {
    let born = vec![class("C_INIT_CreateWithinSphereTransform", vec![]), init(Attribute::RADIUS, num(2.0)), init(Attribute::LIFETIME, num(9.0))];
    let file = effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", arr([born, inits].concat())), ("m_Operators", arr(operators))]);
    let mut sim = sim(&file, 1);
    sim.set_world(world);
    sim.set_point(0, ControlPoint::at([10.0, 20.0, z]));
    sim
}

fn vector(sim: &Sim, a: Attribute) -> [f32; 3] {
    sim.particles().vector(a, 0)
}

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3), "{a:?} is not {b:?}");
}

/// A particle born at (10, 20, 50) and put on the ground.
fn placed(world: Arc<dyn World>, fields: Vec<(&str, Node)>) -> Sim {
    let mut sim = over(world, 50.0, vec![class("C_INIT_PositionPlaceOnGround", fields)], vec![]);
    sim.step(FRAME);
    sim
}

fn ground() -> Arc<dyn World> {
    Arc::new(FlatGround::default())
}

fn missing(behavior: &str) -> Vec<(&'static str, Node)> {
    vec![("m_nTraceMissBehavior", s(behavior))]
}

// 13C680
#[test]
fn a_new_particle_goes_to_the_ground() {
    let at = |fields| {
        let sim = placed(ground(), fields);
        assert_eq!(vector(&sim, Attribute::POSITION), vector(&sim, Attribute::PREVIOUS_POSITION));
        vector(&sim, Attribute::POSITION)
    };
    close(at(vec![]), [10.0, 20.0, 0.0]);
    close(at(vec![("m_flOffset", num(5.0))]), [10.0, 20.0, 5.0]);
    close(at(vec![("m_flOffset", num(5.0)), ("m_flOffsetByRadiusFactor", num(1.5))]), [10.0, 20.0, 8.0]);
    // The height above the point counts from where the line starts.
    close(at(vec![("m_nPreserveOffsetCP", int(0))]), [10.0, 20.0, 0.1]);
}

// 13D91A
#[test]
fn without_ground_a_new_particle_falls_stays_or_dies() {
    let after = |fields| {
        let sim = placed(Arc::new(Empty), fields);
        (vector(&sim, Attribute::POSITION), sim.particles().float(Attribute::LIFETIME, 0))
    };
    let (place, life) = after(vec![]);
    close(place, [10.0, 20.0, -77.9]);
    assert_eq!(life, 9.0);
    assert_eq!(after(missing("PARTICLE_TRACE_MISS_BEHAVIOR_NONE")), ([10.0, 20.0, 50.0], 9.0));
    assert_eq!(after(missing("PARTICLE_TRACE_MISS_BEHAVIOR_KILL")), ([10.0, 20.0, 50.0], -1.0));
    // Inside of something is not a miss.
    let solid = Fixed::new(Some(Hit { fraction: 1.0, start_solid: true, ..SLOPE }));
    assert_eq!(placed(solid, missing("PARTICLE_TRACE_MISS_BEHAVIOR_KILL")).particles().float(Attribute::LIFETIME, 0), 9.0);
}

#[test]
fn the_offset_of_a_new_particle_is_along_the_line_and_not_the_slope() {
    let world = Fixed::new(Some(SLOPE));
    let sim = placed(
        Arc::clone(&world) as Arc<dyn World>,
        vec![("m_flOffset", num(5.0)), ("m_bSetNormal", yes()), ("m_bIncludeWater", yes()), ("m_nIgnoreCP", int(3)), ("m_CollisionGroupName", s("Debris"))],
    );
    close(vector(&sim, Attribute::POSITION), [10.0, 20.0, -8.9]);
    assert_eq!(vector(&sim, Attribute::NORMAL), [0.6, 0.0, 0.8]);
    let [ray] = world.rays()[..] else { panic!("{:?}", world.rays()) };
    close(ray.start, [10.0, 20.0, 50.1]);
    close(ray.end, [10.0, 20.0, -77.9]);
    assert_eq!((ray.mask, ray.group, ray.set, ray.ignore), (0x1D_B001, Group::Debris, TraceSet::All, Some(3)));
}
