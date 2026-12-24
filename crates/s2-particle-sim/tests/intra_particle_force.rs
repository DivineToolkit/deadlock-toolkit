//! `C_OP_IntraParticleForce` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, Sim};

/// Two particles, 10 apart on the x axis.
fn run(fields: Vec<(&str, Node)>, frames: usize) -> Sim {
    let number = obj(vec![("m_nType", s("PF_TYPE_PARTICLE_NUMBER")), ("m_nMapType", s("PF_MAP_TYPE_MULT")), ("m_flMultFactor", num(5.0))]);
    let at = obj(vec![
        ("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")),
        ("m_FloatComponentX", number),
        ("m_FloatComponentY", num(0.0)),
        ("m_FloatComponentZ", num(0.0)),
    ]);
    let place = class("C_INIT_InitVec", vec![("m_nOutputField", int(0)), ("m_InputValue", at)]);
    let system = effect(vec![
        ("m_flConstantLifespan", num(100.0)),
        ("m_flConstantRadius", num(1.0)),
        ("m_Emitters", arr(vec![burst(2.0)])),
        ("m_Initializers", arr(vec![place])),
        ("m_Operators", arr(vec![class("C_OP_BasicMovement", vec![])])),
        ("m_ForceGenerators", arr(vec![class("C_OP_IntraParticleForce", fields)])),
    ]);
    let mut sim = sim(&system, 1);
    for _ in 0..frames {
        sim.step(FRAME);
    }
    sim
}

fn apart(sim: &Sim) -> f32 {
    let [a, b] = [0, 1].map(|i| sim.particles().vector(Attribute::POSITION, i)[0]);
    b - a
}

fn push(strength: f64) -> Vec<(&'static str, Node)> {
    vec![("m_flRepulsionMaxDistance", num(20.0)), ("m_flRepulsionMaxStrength", num(strength))]
}

fn pull(strength: f64) -> Vec<(&'static str, Node)> {
    vec![("m_flAttractionMaxDistance", num(20.0)), ("m_flAttractionMaxStrength", num(strength))]
}

#[test]
fn they_pull_together_or_push_apart() {
    let still = apart(&run(vec![], 3));
    assert!(apart(&run(pull(50.0), 3)) < still - 0.01);
    let wide = push(50.0).into_iter().chain([("m_flAttractionMaxDistance", num(20.0))]).collect();
    assert!(apart(&run(wide, 3)) > still + 0.01);
}

// 1178CB: the box is that of the last frame, and the first has none.
#[test]
fn the_first_frame_has_no_force() {
    assert_eq!(apart(&run(pull(50.0), 1)), apart(&run(vec![], 1)));
}

// 11793D: how far to look is the distance of the pull, also for the push.
#[test]
fn a_push_reaches_no_further_than_the_pull() {
    let still = apart(&run(vec![], 3));
    assert_eq!(apart(&run(push(50.0), 3)), still);
    let all = push(50.0).into_iter().chain([("m_bUseAABB", no())]).collect();
    assert!(apart(&run(all, 3)) > still + 0.01);
}

fn no() -> Node {
    Node::new(s2_kv3::WireType::False, s2_kv3::Val::None)
}
