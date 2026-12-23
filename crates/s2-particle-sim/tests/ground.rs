//! The classes that look for ground, over the flat ground every simulation starts with and in other worlds.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use s2_kv3::Node;
use s2_particle_sim::world::{Empty, FlatGround, Group, Hit, Ray, TraceSet};
use s2_particle_sim::{Attribute, ControlPoint, Sim, World};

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

/// The heights after each of the frames, with point 0 where `points` says before it.
fn held(world: Arc<dyn World>, fields: Vec<(&str, Node)>, points: &[f32]) -> Vec<f32> {
    let mut sim = over(world, 50.0, vec![], vec![class("C_OP_MovementPlaceOnGround", fields)]);
    let heights = points.iter().map(|x| {
        sim.set_point(0, ControlPoint::at([*x, 20.0, 50.0]));
        sim.step(0.05);
        vector(&sim, Attribute::POSITION)[2]
    });
    heights.collect()
}

// 1F5660
#[test]
fn a_living_particle_is_held_to_the_ground() {
    assert_eq!(held(ground(), vec![], &[10.0; 3])[1..], [0.0; 2]);
    assert_eq!(held(ground(), vec![("m_flOffset", num(3.0)), ("m_bScaleOffset", yes())], &[10.0; 3])[1..], [6.0; 2]);
    // Without ground it sinks by half the line in each step, or stays.
    let fall = held(Arc::new(Empty), vec![], &[10.0; 4]);
    assert_eq!(fall[2] - fall[1], -64.0);
    assert_eq!(fall[3] - fall[2], -64.0);
    assert_eq!(held(Arc::new(Empty), missing("PARTICLE_TRACE_MISS_BEHAVIOR_NONE"), &[10.0; 3]), [50.0; 3]);
}

#[test]
fn the_offset_of_a_living_particle_is_along_the_slope_when_it_takes_the_normal() {
    let place = |fields| {
        let mut sim = over(Fixed::new(Some(SLOPE)), 50.0, vec![], vec![class("C_OP_MovementPlaceOnGround", fields)]);
        (0..2).for_each(|_| _ = sim.step(FRAME));
        vector(&sim, Attribute::POSITION)
    };
    close(place(vec![("m_flOffset", num(5.0)), ("m_bSetNormal", yes())]), [13.0, 20.0, 54.0]);
    close(place(vec![("m_flOffset", num(5.0))]), [10.0, 20.0, 55.0]);
}

// 1F5A11: a line only when the point has moved, and a glide in between.
#[test]
fn a_particle_glides_to_the_ground_it_found() {
    let world = Fixed::new(Some(Hit { position: [10.0, 20.0, 0.0], ..SLOPE }));
    let fields = vec![("m_nRefCP1", int(0)), ("m_nLerpCP", int(0)), ("m_flLerpRate", num(0.1)), ("m_flTolerance", num(64.0))];
    let heights = held(Arc::clone(&world) as Arc<dyn World>, fields, &[10.0, 10.0, 10.0, 10.0, 110.0]);
    let from = heights.iter().position(|z| *z == 50.0).unwrap_or(9);
    let glide = &heights[from..from + 3];
    assert!(glide[0] == 50.0 && (glide[1] - 25.0).abs() < 1e-3 && glide[2].abs() < 1e-3, "{heights:?}");
    assert_eq!(world.rays().len(), 2);
}
