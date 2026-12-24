//! `C_OP_DecayMaintainCount`: the particles there are too many of, killed at once or after a delay.

mod common;

use common::*;
use s2_kv3::{Node, Val, WireType};
use s2_particle_sim::{Attribute, Sim};

const TICK: f32 = 0.0625;

fn system(life: f64, fields: Vec<(&str, Node)>) -> Sim {
    let keep = class("C_OP_DecayMaintainCount", fields);
    sim(&effect(vec![("m_flConstantLifespan", num(life)), ("m_Emitters", arr(vec![burst(5.0)])), ("m_Operators", arr(vec![keep]))]), 5)
}

fn no() -> Node {
    Node::new(WireType::False, Val::None)
}

fn ids(s: &Sim) -> Vec<i32> {
    (0..s.particles().len()).map(|i| s.particles().int(Attribute::ID, i)).collect()
}

// 1D8230
#[test]
fn the_oldest_or_the_newest_go_and_the_rest_keep_their_order() {
    let left = |fields| {
        let mut s = system(9.0, fields);
        s.step(TICK);
        ids(&s)
    };
    let all = left(vec![("m_nParticlesToMaintain", int(5))]);
    assert_eq!(all.len(), 5);
    assert_eq!(left(vec![("m_nParticlesToMaintain", int(3))]), all[2..]);
    assert_eq!(left(vec![("m_nParticlesToMaintain", int(3)), ("m_bKillNewest", yes())]), all[..3]);
    // 5 times a half, rounded down.
    assert_eq!(left(vec![("m_nParticlesToMaintain", int(5)), ("m_flScale", num(0.5))]), all[3..]);
}

#[test]
fn a_delay_marks_a_particle_with_a_negative_lifetime_first() {
    let mut s = system(9.0, vec![("m_nParticlesToMaintain", int(3)), ("m_flDecayDelay", num(0.125))]);
    s.step(TICK);
    let lives = s.floats(Attribute::LIFETIME);
    assert!(lives[0] < 0.0 && lives[1] < 0.0, "{lives:?}");
    assert_eq!(lives[2..], [9.0; 3]);
    // Those that wait are not counted again.
    s.step(TICK);
    s.step(TICK);
    assert_eq!(s.floats(Attribute::LIFETIME), lives);
    s.step(TICK);
    assert_eq!(s.floats(Attribute::LIFETIME), [9.0; 3]);
}

#[test]
fn particles_die_of_age_only_when_asked() {
    let after = |fields| {
        let mut s = system(0.25, fields);
        (0..5).for_each(|_| _ = s.step(TICK));
        s.particles().len()
    };
    assert_eq!(after(vec![("m_nParticlesToMaintain", int(9)), ("m_bLifespanDecay", no())]), 5);
    assert_eq!(after(vec![("m_nParticlesToMaintain", int(9)), ("m_bLifespanDecay", yes())]), 0);
}

// 1D8230: with a delay too the newest are the ones marked.
#[test]
fn a_delay_marks_the_newest_when_asked() {
    let fields = vec![("m_nParticlesToMaintain", int(3)), ("m_flDecayDelay", num(0.125)), ("m_bKillNewest", yes())];
    let mut s = system(9.0, fields);
    s.step(TICK);
    let marked: Vec<_> = (0..s.particles().len()).map(|i| s.particles().float(Attribute::LIFETIME, i) < 0.0).collect();
    assert_eq!(marked, [false, false, false, true, true]);
}
