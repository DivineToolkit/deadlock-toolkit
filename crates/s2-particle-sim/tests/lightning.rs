//! `C_OP_LightningSnapshotGenerator` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim};

/// Particles that take the points of a bolt from (0, 0, 0) to (8, 0, 0), or as many of them as there are.
fn bolt(more: Vec<(&str, Node)>) -> Sim {
    let point = |name, n| (name, int(n));
    let mut fields = vec![point("m_nCPSnapshot", 2), point("m_nCPStartPnt", 3), point("m_nCPEndPnt", 4)];
    let plain = [("m_flSegments", 2.0), ("m_flOffset", 0.0), ("m_flOffsetDecay", 0.5), ("m_flRecalcRate", 0.0), ("m_flUVScale", 1.0)];
    fields.extend(plain.map(|(name, v)| (name, num(v))));
    fields.extend([("m_flSplitRate", 0.0), ("m_flRadiusStart", 1.0), ("m_flRadiusEnd", 3.0)].map(|(name, v)| (name, num(v))));
    fields.retain(|(name, _)| more.iter().all(|(other, _)| other != name));
    fields.extend(more);
    let take =
        |a: i64| class("C_INIT_InitFromCPSnapshot", vec![("m_nControlPointNumber", int(2)), ("m_nAttributeToWrite", int(a)), ("m_nLocalSpaceCP", int(-1))]);
    let late = class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(12.0)), ("m_flStartTime", num(0.05))]);
    let mut sim = sim(
        &effect(vec![
            ("m_nMaxParticles", int(200)),
            ("m_Emitters", arr(vec![late])),
            ("m_Initializers", arr([0, 3, 16].map(take).to_vec())),
            ("m_PreEmissionOperators", arr(vec![class("C_OP_LightningSnapshotGenerator", fields)])),
        ]),
        1,
    );
    assert!(sim.program().report().is_exact(), "{:?}", sim.program().report());
    sim.set_point(4, ControlPoint { position: [8.0, 0.0, 0.0], ..ControlPoint::default() });
    (0..8).for_each(|_| _ = sim.step(FRAME));
    sim
}

fn along(sim: &Sim) -> Vec<f32> {
    (0..sim.count()).map(|i| sim.particles().vector(Attribute::POSITION, i)[0]).collect()
}

// 291C80
#[test]
fn a_bolt_is_halved_again_and_again() {
    let sim = bolt(vec![]);
    // Seven points, taken in turn: five of the bolt and two that end it.
    assert_eq!(along(&sim), [0.0, 2.0, 4.0, 6.0, 8.0, 8.0, 8.0, 0.0, 2.0, 4.0, 6.0, 8.0]);
    assert_eq!(sim.floats(Attribute::RADIUS)[..7], [1.0, 1.5, 2.0, 2.5, 3.0, 0.0, 0.0]);
    assert_eq!(sim.floats(Attribute::ALPHA2)[..7], [1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0]);
}

#[test]
fn a_pool_is_filled_up_with_its_end() {
    let sim = bolt(vec![("m_flDedicatedPool", num(10.0))]);
    assert_eq!(along(&sim)[..11], [0.0, 2.0, 4.0, 6.0, 8.0, 8.0, 8.0, 8.0, 8.0, 8.0, 0.0]);
}

// 291350
#[test]
fn a_fork_begins_at_its_corner() {
    let sim = bolt(vec![("m_flSegments", num(1.0)), ("m_flSplitRate", num(0.25)), ("m_flRecursionSplitScale", num(10.0))]);
    // All the depth there is is used up, so nothing forks.
    assert_eq!(along(&sim)[..6], [0.0, 4.0, 8.0, 8.0, 8.0, 0.0]);
    let sim = bolt(vec![("m_flSplitRate", num(0.25)), ("m_flRecursionSplitScale", num(10.0))]);
    assert_eq!(along(&sim)[..10], [0.0, 2.0, 4.0, 6.0, 8.0, 8.0, 8.0, 4.0, 4.0, 4.0]);
    assert_eq!(sim.floats(Attribute::ALPHA2)[4..10], [1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn an_offset_moves_all_but_the_ends() {
    let sim = bolt(vec![("m_flOffset", num(1.0))]);
    let x = along(&sim);
    assert_eq!((x[0], x[4], x[5]), (0.0, 8.0, 8.0));
    assert!((1..4).all(|k| x[k] != 2.0 * k as f32 && (x[k] - 2.0 * k as f32).abs() < 3.0), "{x:?}");
}
