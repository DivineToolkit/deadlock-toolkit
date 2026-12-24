//! Particles that match their neighbours, fade as tracers or keep a line.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, Sim};

/// No longer than the longest step there is.
const STEP: f32 = 0.0625;

fn moved(count: f64, mut inits: Vec<Node>, operator: Node) -> Sim {
    let still = class("C_INIT_InitVec", vec![("m_nOutputField", int(2)), ("m_InputValue", nums(&[0.0; 3]))]);
    inits.push(still);
    let file = effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(inits)), ("m_Operators", arr(vec![operator]))]);
    sim(&file, 1)
}

fn anywhere() -> Node {
    class("C_INIT_CreateWithinSphereTransform", vec![("m_fRadiusMin", num(10.0)), ("m_fRadiusMax", num(20.0))])
}

fn places(sim: &Sim) -> Vec<[f32; 3]> {
    (0..sim.count()).map(|i| sim.particles().vector(Attribute::POSITION, i)).collect()
}

fn length(v: [f32; 3]) -> f32 {
    v.iter().map(|v| v * v).sum::<f32>().sqrt()
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    v.map(|c| c / length(v))
}

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2e-3), "{a:?} is not {b:?}");
}

// 1F3EB0, 1F3E00: the way turns towards the mean of the step before and the speed goes towards its mean.
#[test]
fn particles_match_their_neighbours_of_the_step_before() {
    let fields = vec![("m_flNeighborDistance", num(-1.0)), ("m_flDirScale", num(0.25)), ("m_flSpdScale", num(0.75)), ("m_nCPBroadcast", int(3))];
    let mut sim = moved(2.0, vec![anywhere()], class("C_OP_VelocityMatchingForce", fields));
    sim.step(STEP);
    // Without a mean nothing moves, so the previous position, the origin, gives each its velocity.
    let before = places(&sim);
    let ways: Vec<_> = before.iter().map(|p| p.map(|c| c / STEP)).collect();
    let sum: [f32; 3] = std::array::from_fn(|k| ways[0][k] + ways[1][k]);
    let (mean, speed) = (unit(sum), (length(ways[0]) + length(ways[1])) * 0.5);
    assert_eq!(sim.points().get(3).position, [sim.points().get(3).position[0]; 3]);
    assert!((sim.points().get(3).position[0] - speed).abs() < 2e-2);
    close(sim.points().get(3).forward, mean);
    sim.step(STEP);
    for (after, way) in places(&sim).into_iter().zip(ways) {
        let own = unit(way);
        let turned = unit(std::array::from_fn(|k| (mean[k] - own[k]) * 0.25 + own[k]));
        let matched = (speed - length(way)) * 0.75 + length(way);
        close(after, turned.map(|c| c * matched * STEP));
    }
}

/// Six particles of this lifetime with a trail of 1, and their places and trails after each step.
fn tracers(life: f64) -> Vec<Vec<([f32; 3], f32)>> {
    let inits = vec![anywhere(), init(Attribute::LIFETIME, num(life)), init(Attribute::TRAIL_LENGTH, num(1.0))];
    let mut sim = moved(6.0, inits, class("C_OP_FadeAndKillForTracers", vec![]));
    (0..3)
        .map(|_| {
            sim.step(STEP);
            (0..sim.count()).map(|i| (sim.particles().vector(Attribute::POSITION, i), sim.particles().float(Attribute::TRAIL_LENGTH, i))).collect()
        })
        .collect()
}

// 1C8410: a particle that dies within the step is drawn as far as it lived, and goes with the next one. The first four
// take the cut at their place in the four, so the first two are cut twice.
#[test]
fn a_dying_tracer_is_cut_and_goes_a_step_later() {
    let [born, died, after]: [_; 3] = tracers(0.09375).try_into().unwrap_or_default();
    assert_eq!((born.len(), died.len(), after.len()), (6, 6, 0));
    for (i, ((place, trail), (from, _))) in died.iter().zip(&born).enumerate() {
        let cut: f32 = match i {
            0 | 1 => 0.25,
            2 | 3 => 0.5,
            _ => 1.0,
        };
        close(*place, from.map(|c| c * cut));
        assert!((trail - cut).abs() < 1e-5, "{i} {trail}");
    }
    // One whose life ended where the step before did goes at once.
    let ends: Vec<_> = tracers(0.0625).iter().map(Vec::len).collect();
    assert_eq!(ends, [6, 0, 0]);
}

// 1F4CE0: a line through the mean, the first particle at the far end, a step of the offset apart.
#[test]
fn particles_keep_a_line_in_their_order() {
    for (by_radius, size) in [(false, 1.0), (true, 2.0)] {
        let mut fields = vec![("m_vecOffset", nums(&[0.0, 0.0, 4.0]))];
        if by_radius {
            fields.push(("m_bRadiusScale", yes()));
        }
        let at = class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", nums(&[1.0, 2.0, 3.0]))]);
        let mut sim = moved(3.0, vec![at, init(Attribute::RADIUS, num(2.0))], class("C_OP_MovementMaintainOffset", fields));
        sim.step(STEP);
        assert_eq!(places(&sim), [4.0, 0.0, -4.0].map(|z| [1.0, 2.0, 3.0 + z * size]));
    }
}
