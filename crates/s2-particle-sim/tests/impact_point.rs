//! `C_OP_SetControlPointToImpactPoint` and what it leaves of its point.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::world::{Empty, FlatGround, Hit, Ray};
use s2_particle_sim::{ControlPoint, Reason, Sim, World};

fn looking(world: Arc<dyn World>, fields: Vec<(&str, Node)>) -> Sim {
    let class = class("C_OP_SetControlPointToImpactPoint", [vec![("m_nCPIn", int(4)), ("m_nCPOut", int(3))], fields].concat());
    let mut sim = sim(&effect(vec![("m_PreEmissionOperators", arr(vec![class])), ("m_Emitters", arr(vec![burst(1.0)]))]), 1);
    sim.set_world(world);
    sim.set_point(4, ControlPoint { forward: [0.6, 0.0, -0.8], ..ControlPoint::at([10.0, 20.0, 40.0]) });
    sim.step(0.1);
    sim
}

fn ground() -> Arc<dyn World> {
    Arc::new(FlatGround::default())
}

fn down() -> (&'static str, Node) {
    ("m_vecTraceDir", nums(&[0.0, 0.0, -2.0]))
}

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3), "{a:?} is not {b:?}");
}

#[test]
fn its_line_counts_as_unproven() {
    let class = class("C_OP_SetControlPointToImpactPoint", vec![]);
    let why = reasons(&effect(vec![("m_PreEmissionOperators", arr(vec![class]))]));
    assert!(matches!(why[..], [Reason::Unproven(_)]), "{why:?}");
}

#[test]
fn a_caller_can_ask_a_world() {
    let ray = Ray::new([1.0, 2.0, 30.0], [1.0, 2.0, -10.0]);
    assert_eq!(FlatGround::default().trace(&ray).map(|h| h.position), Some([1.0, 2.0, 0.0]));
}

// 289180
#[test]
fn the_point_goes_to_where_the_line_ends() {
    let point = |fields| looking(ground(), fields).points().get(3);
    let found = point(vec![down(), ("m_flOffset", num(12.0))]);
    close(found.position, [10.0, 20.0, 12.0]);
    assert_eq!((found.forward, found.left, found.up), ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]));
    // Without a direction it goes along the forward of the point it starts at.
    close(point(vec![("m_flOffset", num(5.0))]).position, [37.0, 20.0, 4.0]);
    // Of the six sides only one meets the ground.
    close(point(vec![("m_bTraceToClosestSurface", yes())]).position, [10.0, 20.0, 0.0]);
}

/// Walls round the point at (10, 20, 40), so far away on each side.
#[derive(Debug)]
struct Room([f32; 6]);

impl World for Room {
    fn trace(&self, ray: &Ray) -> Option<Hit> {
        let way: [f32; 3] = std::array::from_fn(|k| ray.end[k] - ray.start[k]);
        let k = (0..3).find(|k| way[*k] != 0.0)?;
        let far = self.0[2 * k + usize::from(way[k] < 0.0)];
        let fraction = far / way[k].abs();
        let mut normal = [0.0; 3];
        normal[k] = -way[k].signum();
        let position = std::array::from_fn(|k| ray.start[k] + way[k] * fraction);
        (fraction < 1.0).then_some(Hit { fraction, position, normal, start_solid: false, is_world: true })
    }
}

// 289180
#[test]
fn the_nearest_surface_of_all_sides_counts() {
    let nearest = |far| {
        let p = looking(Arc::new(Room(far)), vec![("m_bTraceToClosestSurface", yes())]).points().get(3);
        (p.position, p.forward)
    };
    let (place, forward) = nearest([9.0, 7.0, 3.0, 5.0, 8.0, 6.0]);
    close(place, [10.0, 23.0, 40.0]);
    assert_eq!(forward, [0.0, -1.0, 0.0]);
    close(nearest([9.0, 7.0, 6.0, 5.0, 2.0, 6.0]).0, [10.0, 20.0, 42.0]);
}

#[test]
fn a_miss_only_turns_the_point() {
    let point = |fields| looking(Arc::new(Empty), fields).points().get(3);
    let turned = point(vec![down()]);
    assert_eq!((turned.position, turned.forward), ([0.0; 3], [0.0, 0.0, 1.0]));
    assert_eq!(point(vec![]).forward, ControlPoint::default().forward);
    close(point(vec![down(), ("m_flTraceLength", num(30.0)), ("m_bSetToEndpoint", yes())]).position, [10.0, 20.0, 10.0]);
}

// 2891A6. The first look is at 0 s, the next at the first step past 0.25 s.
#[test]
fn it_looks_again_after_its_time() {
    let mut sim = looking(ground(), vec![down(), ("m_flUpdateRate", num(0.25))]);
    sim.set_point(4, ControlPoint::at([0.0, 0.0, 40.0]));
    let places = [0; 4].map(|_| {
        sim.step(0.1);
        sim.points().get(3).position[0]
    });
    assert_eq!(places, [10.0, 0.0, 0.0, 0.0]);
}
