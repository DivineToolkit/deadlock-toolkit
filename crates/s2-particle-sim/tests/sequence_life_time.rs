//! `C_INIT_SequenceLifeTime` in a running system.

mod common;

use std::sync::Arc;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::world::{Hit, Ray, World};
use s2_particle_sim::{Attribute, Reason, Sim};

#[derive(Debug)]
struct Sheets;

impl World for Sheets {
    fn trace(&self, _: &Ray) -> Option<Hit> {
        None
    }

    fn sequence_times(&self, texture: &str) -> Option<Vec<f32>> {
        match texture {
            "a.vtex" => Some(vec![8.0, 0.0, 12.0]),
            "b.vtex" => Some(vec![2.0]),
            "none.vtex" => Some(vec![]),
            _ => None,
        }
    }
}

fn draws(renderer: &str, layers: &[(&str, bool)]) -> Node {
    let layer = |(name, on): &(&str, bool)| {
        obj(vec![("m_hTexture", res(name)), ("m_bEnabled", if *on { yes() } else { Node::new(s2_kv3::WireType::False, s2_kv3::Val::None) })])
    };
    class(renderer, vec![("m_vecTexturesInput", arr(layers.iter().map(layer).collect()))])
}

/// Particles with the sequences 0 to 3.
fn play_by(rate: f64, renderers: Vec<Node>) -> Sim {
    let numbers = class("C_INIT_RandomSequence", vec![("m_nSequenceMin", int(0)), ("m_nSequenceMax", int(3)), ("m_bLinear", yes())]);
    let inits = vec![numbers, class("C_INIT_SequenceLifeTime", vec![("m_flFramerate", num(rate))])];
    let lists = vec![("m_Emitters", arr(vec![burst(4.0)])), ("m_Initializers", arr(inits)), ("m_Renderers", arr(renderers))];
    let mut sim = sim(&effect([vec![("m_flConstantLifespan", num(5.0))], lists].concat()), 1);
    sim.set_world(Arc::new(Sheets));
    sim.step(FRAME);
    sim
}

fn lives(rate: f64, renderers: Vec<Node>) -> Vec<f32> {
    let sim = play_by(rate, renderers);
    assert_eq!(sim.remarks(), []);
    sim.floats(Attribute::LIFETIME)
}

// 14E320
#[test]
fn particles_live_as_long_as_their_sequence() {
    // No time and no such sequence are both one second.
    assert_eq!(lives(4.0, vec![draws("C_OP_RenderSprites", &[("a.vtex", true)])]), [2.0, 1.0, 3.0, 1.0]);
    assert_eq!(lives(0.0, vec![draws("C_OP_RenderSprites", &[("a.vtex", true)])]), [5.0; 4]);
}

#[test]
fn the_first_sheet_of_the_renderers_counts() {
    let none = || draws("C_OP_RenderSprites", &[("none.vtex", true), ("a.vtex", true)]);
    assert_eq!(
        lives(4.0, vec![none(), draws("C_OP_RenderRopes", &[("a.vtex", false), ("b.vtex", true)]), draws("C_OP_RenderTrails", &[("a.vtex", true)])])[0],
        0.5
    );
    assert_eq!(lives(4.0, vec![none()]), [5.0; 4]);
    assert_eq!(lives(4.0, vec![]), [5.0; 4]);
}

#[test]
fn a_sheet_nobody_knows_is_told_of() {
    let layers = |names: &[&str]| vec![draws("C_OP_RenderSprites", &names.iter().map(|n| (*n, true)).collect::<Vec<_>>())];
    // One further on does not stand in for it.
    let mut sim = play_by(4.0, [layers(&["unknown.vtex"]), layers(&["a.vtex"])].concat());
    assert_eq!((sim.floats(Attribute::LIFETIME), sim.remarks()), (vec![5.0; 4], vec![Reason::SheetTimes]));
    assert!(!sim.is_exact());
    sim.restart();
    assert_eq!(sim.remarks(), []);
    sim.step(FRAME);
    assert_eq!(sim.remarks(), [Reason::SheetTimes]);
    // Nobody asks behind the first, nor at rate 0.
    assert_eq!(play_by(4.0, [layers(&["a.vtex"]), layers(&["unknown.vtex"])].concat()).remarks(), []);
    assert_eq!(play_by(0.0, layers(&["unknown.vtex"])).remarks(), []);
}
