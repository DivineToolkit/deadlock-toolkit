//! `C_INIT_PointList` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim};

const POINTS: [[f32; 3]; 3] = [[0.0; 3], [10.0, 0.0, 0.0], [10.0, 30.0, 0.0]];

fn played(count: f64, mut fields: Vec<(&str, Node)>) -> Sim {
    let places = (0..3).map(|i| obj(vec![("m_nControlPoint", int(i)), ("m_vOffset", nums(&[0.0, 0.0, 1.0]))])).collect();
    fields.push(("m_pointList", arr(places)));
    let file = effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(vec![class("C_INIT_PointList", fields)]))]);
    let mut sim = sim(&file, 5);
    for (i, p) in POINTS.iter().enumerate() {
        sim.set_point(i, ControlPoint::at(*p));
    }
    sim.step(FRAME);
    sim
}

fn places(sim: &Sim, field: Attribute) -> Vec<[f32; 3]> {
    (0..sim.particles().len()).map(|i| sim.particles().vector(field, i)).collect()
}

#[test]
fn particles_take_the_points_in_turn() {
    let sim = played(4.0, vec![]);
    let all = [[0.0, 0.0, 1.0], [10.0, 0.0, 1.0], [10.0, 30.0, 1.0], [0.0, 0.0, 1.0]];
    assert_eq!(places(&sim, Attribute::POSITION), all);
    assert_eq!(places(&sim, Attribute::PREVIOUS_POSITION), all);
}

// 165206: the previous position goes to the particle with the number of the leg.
#[test]
fn along_the_line_the_previous_position_goes_to_another() {
    let sim = played(5.0, vec![("m_bPlaceAlongPath", yes()), ("m_nNumPointsAlongPath", int(5))]);
    let at = [[0.0, 0.0, 1.0], [10.0, 0.0, 1.0], [10.0, 10.0, 1.0], [10.0, 20.0, 1.0], [10.0, 30.0, 1.0]];
    assert_eq!(places(&sim, Attribute::POSITION), at);
    assert_eq!(places(&sim, Attribute::PREVIOUS_POSITION), [[0.0; 3], at[1], at[4], [0.0; 3], [0.0; 3]]);
}
