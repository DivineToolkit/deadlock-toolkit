//! `C_OP_EndCapDecay`, `1D7450`.

mod common;

use common::*;
use s2_particle_sim::Attribute;

// The counts are the engine's own.
#[test]
fn nothing_dies_before_the_endcap_and_then_only_after_twice_its_start() {
    let e = effect(vec![
        ("m_nMaxParticles", int(16)),
        ("m_Emitters", arr(vec![burst(4.0)])),
        ("m_Initializers", arr(vec![init(Attribute::LIFETIME, num(0.25))])),
        ("m_Operators", arr(vec![class("C_OP_EndCapDecay", vec![])])),
    ]);
    let mut sim = sim(&e, 1);
    let counts: Vec<usize> = (0..24)
        .map(|k| {
            if k == 8 {
                sim.stop_as_abilities_do();
            }
            sim.step(0.0625);
            sim.count()
        })
        .collect();
    assert_eq!(counts, [[4; 19].as_slice(), &[0; 5]].concat());
}
