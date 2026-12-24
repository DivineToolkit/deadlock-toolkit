//! What a distance cull tells the children of the particles it removes.

mod common;

use common::*;

const STEP: f32 = 0.0625;

/// The particles of the child after one step, of three the parent's cull removes.
fn heard(event: &str) -> usize {
    let cull = class("C_OP_DistanceCull", vec![("m_flDistance", num(10.0)), ("m_bCullInside", yes())]);
    let list = arr(vec![obj(vec![("m_ChildRef", res("a"))])]);
    let parent = effect(vec![("m_Emitters", arr(vec![burst(3.0)])), ("m_Operators", arr(vec![cull])), ("m_Children", list)]);
    let emitter =
        class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(1.0)), ("m_flInitFromKilledParentParticles", num(2.0)), ("m_nEventType", s(event))]);
    let mut sim = play(&vec![("root", parent), ("a", effect(vec![("m_Emitters", arr(vec![emitter]))]))]);
    sim.step(STEP);
    sim.systems()[1].particles().len()
}

// 1F1CD0
#[test]
fn a_child_hears_of_the_particles_a_distance_cull_removes() {
    assert_eq!(heard("PARTICLE_EVENT_TYPE_MASK_KILLED_ON_CULL"), 6);
    assert_eq!(heard("PARTICLE_EVENT_TYPE_MASK_CULLED_ON_SPAWN"), 0);
}
