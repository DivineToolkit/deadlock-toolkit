//! Where an effect stands among others that are drawn far to near.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{ControlPoint, Sim};

const EYE: [f32; 3] = [3.0, 4.0, 0.0];

/// One particle of radius 5 at the first control point, in a box without a margin.
fn one(more: Vec<(&str, Node)>) -> Vec<(&str, Node)> {
    let mut all = vec![
        ("m_BoundingBoxMin", nums(&[0.0; 3])),
        ("m_BoundingBoxMax", nums(&[0.0; 3])),
        ("m_Emitters", arr(vec![burst(1.0)])),
        ("m_Initializers", arr(vec![class("C_INIT_CreateWithinSphereTransform", vec![])])),
    ];
    all.retain(|(name, _)| more.iter().all(|(other, _)| other != name));
    all.extend(more);
    all
}

fn shown(mut sim: Sim) -> Sim {
    sim.set_point(0, ControlPoint::at([20.0, 0.0, 0.0]));
    sim.set_point(3, ControlPoint::at([3.0, 4.0, 7.0]));
    sim.step(0.1);
    sim
}

// 1C8C0
#[test]
fn an_effect_is_sorted_by_its_middle_or_a_point_and_its_bias() {
    let of = |more| shown(sim(&effect(one(more)), 1));
    let far = |more| of(more).sort_distance(EYE);
    assert_eq!(of(vec![]).sort_place(), [20.0, 0.0, 0.0]);
    assert_eq!(far(vec![]), ((17.0_f32 * 17.0 + 16.0).sqrt() * 100.0) as i32);
    assert_eq!(far(vec![("m_nSortOverridePositionCP", int(3))]), 700);
    assert_eq!(far(vec![("m_nSortOverridePositionCP", int(3)), ("m_flDepthSortBias", num(2.5))]), 950);
    assert_eq!(far(vec![("m_nSortOverridePositionCP", int(3)), ("m_flDepthSortBias", num(-50.0))]), 0, "not below 0");
    assert_eq!(far(vec![("m_nSortOverridePositionCP", int(3)), ("m_flDepthSortBias", num(1e12))]), i32::MAX);
    assert_eq!(far(vec![("m_bInfiniteBounds", yes())]), 500, "from the origin");
    assert_eq!(far(vec![("m_BoundingBoxMax", nums(&[0.0, 0.0, 6.0]))]), ((17.0_f32 * 17.0 + 16.0 + 9.0).sqrt() * 100.0) as i32);
}

#[test]
fn what_is_below_counts_for_the_box_alone() {
    let child = || vec![("m_ChildRef", res("child")), ("m_flDelay", num(0.0))];
    let root = effect(one(vec![("m_Children", arr(vec![obj(child())]))]));
    let moved = class("C_INIT_CreateWithinSphereTransform", vec![("m_LocalCoordinateSystemSpeedMin", nums(&[0.0; 3])), ("m_TransformInput", at_point(3))]);
    let below = effect(one(vec![("m_Initializers", arr(vec![moved])), ("m_flDepthSortBias", num(900.0)), ("m_nSortOverridePositionCP", int(0))]));
    let sim = shown(play(&vec![("root", root), ("child", below)]));
    // From 3 - 5 to 20 + 5, from 0 - 5 to 4 + 5 and to 7 + 5.
    assert_eq!(sim.sort_place(), [11.5, 2.0, 3.5]);
    assert_eq!(sim.sort_distance([11.5, 2.0, 0.0]), 350);
}

fn at_point(point: i64) -> Node {
    obj(vec![("m_nType", s("PT_TYPE_CONTROL_POINT")), ("m_nControlPoint", int(point))])
}
