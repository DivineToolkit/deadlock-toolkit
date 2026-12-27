//! What light beams hand to the page.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::{BeamRecord, DrawList};
use s2_particle_sim::Sim;

/// Particles in a row, 10 apart along x.
fn row(count: i64, inits: Vec<Node>, operators: Vec<Node>, renderers: Vec<Node>) -> Sim {
    let places = (0..count).map(|i| obj(vec![("m_nControlPoint", int(9)), ("m_vOffset", nums(&[10.0 * i as f64, 0.0, 0.0]))])).collect();
    let inits = [vec![class("C_INIT_PointList", vec![("m_pointList", arr(places))])], inits].concat();
    sim(
        &effect(vec![
            ("m_Emitters", arr(vec![burst(count as f64)])),
            ("m_Initializers", arr(inits)),
            ("m_Operators", arr(operators)),
            ("m_Renderers", arr(renderers)),
        ]),
        3,
    )
}

fn list(sim: &Sim) -> DrawList {
    let mut list = DrawList::default();
    sim.draw(&mut list);
    list
}

fn beams(count: i64, fields: Vec<(&'static str, Node)>) -> Vec<BeamRecord> {
    let mut sim = row(count, vec![], vec![], vec![class("C_OP_RenderLightBeam", fields)]);
    sim.step(FRAME);
    list(&sim).beams.remove(0).records
}

// 2FCEF0
#[test]
fn one_light_lies_along_all_particles() {
    let all = beams(5, vec![]);
    let [r] = &all[..] else { panic!("{all:?}") };
    assert!((r.center[0] - 20.0).abs() < 1e-4 && (r.half_length - 20.0).abs() < 1e-4, "{r:?}");
    assert_eq!((r.radius, r.range, r.cone), (1.0, 512.0, [180.0; 2]));
    assert!((r.fade - 460.8).abs() < 1e-3);
    // 40 inches of 1000 lumens a metre, for white particles.
    assert!(r.color.iter().all(|c| (c - 10160.0).abs() < 1.0), "{:?}", r.color);
    // +Y is turned along x.
    let [x, y, z, w] = r.rotation;
    let along = [2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x)];
    assert!((along[0].abs() - 1.0).abs() < 1e-5, "{along:?}");
}

#[test]
fn several_lights_share_the_particles_out() {
    let all = beams(6, vec![("m_flNumberOfLightsToCreate", num(3.0))]);
    assert_eq!(all.iter().map(|r| r.center[0].round() as i32).collect::<Vec<_>>(), [5, 25, 45]);
    assert_eq!(beams(6, vec![("m_flNumberOfLightsToCreate", num(3.0)), ("m_nMaxAllowed", int(2))]).len(), 2);
    assert!(beams(1, vec![]).is_empty(), "one particle has no way to lie along");
    assert!(beams(6, vec![("m_flRenderFilter", num(0.5))]).is_empty());
}
