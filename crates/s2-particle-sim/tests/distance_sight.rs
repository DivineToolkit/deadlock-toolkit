//! What the line of sight of `C_OP_DistanceToTransform` does to the distance it remaps.

mod common;

use std::sync::Arc;

use common::*;
use s2_particle_sim::world::FlatGround;
use s2_particle_sim::Attribute;

/// The radius after one step of a particle 30 below the transform, with ground half way.
fn radius(sight: bool, scale: Option<f64>) -> f32 {
    let mut fields = vec![("m_nFieldOutput", int(3)), ("m_flInputMax", num(30.0)), ("m_flOutputMin", num(10.0)), ("m_flOutputMax", num(90.0))];
    if sight {
        fields.push(("m_bLOS", yes()));
    }
    fields.extend(scale.map(|v| ("m_flLOSScale", num(v))));
    let offset = vec![("m_OffsetMin", nums(&[0.0, 0.0, -30.0])), ("m_OffsetMax", nums(&[0.0, 0.0, -30.0]))];
    let file = effect(vec![
        ("m_Emitters", arr(vec![burst(1.0)])),
        ("m_Initializers", arr(vec![class("C_INIT_PositionOffset", offset)])),
        ("m_Operators", arr(vec![class("C_OP_DistanceToTransform", fields)])),
    ]);
    let mut sim = unseeded(&file, 1);
    sim.set_world(Arc::new(FlatGround { z: -15.0 }));
    sim.step(0.0625);
    sim.particles().float(Attribute::RADIUS, 0)
}

// 1EA000: the square 900 is cut by the fraction of the line that is free.
#[test]
fn what_is_in_the_way_shortens_the_distance() {
    assert_eq!(radius(false, None), 90.0);
    assert_eq!(radius(true, Some(1.0)), 50.0);
    // Without a scale a blocked particle counts as at the transform.
    assert_eq!(radius(true, None), 10.0);
}
