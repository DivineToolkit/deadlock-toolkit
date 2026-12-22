//! Scalar ramps, clamps, fades and noise in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, Sim};

fn system(life: f64, count: f64, operators: Vec<Node>) -> Sim {
    let mut s = sim(&effect(vec![("m_flConstantLifespan", num(life)), ("m_Emitters", arr(vec![burst(count)])), ("m_Operators", arr(operators))]), 5);
    s.step(FRAME);
    s
}

// 1C7C90
#[test]
fn fade_and_kill_writes_alpha_and_removes_the_dead() {
    let fade = |strength: f64| {
        class("C_OP_FadeAndKill", vec![("m_flStartFadeOutTime", num(0.0)), ("m_flEndFadeOutTime", num(1.0)), ("m_flOpStrength", num(strength))])
    };
    // Half a life old: the curve is half way to 0.
    let half = f64::from(FRAME) * 2.0;
    assert!((system(half, 2.0, vec![fade(1.0)]).floats(Attribute::ALPHA)[1] - 0.5).abs() < 1e-5);
    assert!((system(half, 1.0, vec![fade(0.5)]).floats(Attribute::ALPHA)[0] - 0.75).abs() < 1e-5);
    assert_eq!(system(f64::from(FRAME) * 0.5, 3.0, vec![fade(1.0)]).count(), 0);
}
