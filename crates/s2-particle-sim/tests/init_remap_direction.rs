//! `C_INIT_RemapInitialDirectionToTransformToVector` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, ControlPoint, Sim};

const OUTPUT: usize = 17;

fn direction() -> Node {
    class(
        "C_INIT_RemapInitialDirectionToTransformToVector",
        vec![("m_TransformInput", obj(vec![("m_nControlPoint", int(1))])), ("m_nFieldOutput", int(OUTPUT as i64))],
    )
}

fn burst_at(count: f64, start: f64) -> Node {
    class("C_OP_InstantaneousEmitter", vec![("m_nParticlesToEmit", num(count)), ("m_flStartTime", num(start))])
}

fn output(sim: &Sim, i: usize) -> [f32; 3] {
    sim.particles().vector(Attribute::new(OUTPUT as i64).unwrap(), i)
}

fn near(a: [f32; 3], b: [f32; 3]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3), "{a:?} {b:?}");
}

// Particles start at 0, so the direction from the point at (-3, -4, 0) is (3, 4, 0).
fn file() -> s2_particle::ParticleFile {
    effect(vec![("m_Emitters", arr(vec![burst_at(18.0, 0.0)])), ("m_Initializers", arr(vec![direction()]))])
}

#[test]
fn a_group_of_four_and_one_particle_alone_scale_differently() {
    let play = |mut sim: Sim| {
        sim.set_point(1, ControlPoint::at([-3.0, -4.0, 0.0]));
        sim.step(FRAME);
        sim
    };
    let alone = play(sim(&file(), 5));
    near(output(&alone, 0), [3.0, 4.0, 0.0]);
    // Four groups run together, dividing by the step before, 0.05 at the start; the last two particles run alone.
    let grouped = play(unseeded(&file(), 5));
    near(output(&grouped, 0), [60.0, 80.0, 0.0]);
    near(output(&grouped, 15), [60.0, 80.0, 0.0]);
    near(output(&grouped, 17), [3.0, 4.0, 0.0]);
}

#[test]
fn a_later_group_writes_the_earlier_particles_again() {
    let file = effect(vec![("m_Emitters", arr(vec![burst_at(1.0, 0.0), burst_at(16.0, 0.02)])), ("m_Initializers", arr(vec![direction()]))]);
    let mut sim = unseeded(&file, 5);
    sim.set_point(1, ControlPoint::at([-3.0, -4.0, 0.0]));
    sim.step(FRAME);
    near(output(&sim, 0), [3.0, 4.0, 0.0]);
    sim.set_point(1, ControlPoint::at([0.0, 0.0, -2.0]));
    sim.step(FRAME);
    near(output(&sim, 0), [0.0, 0.0, 2.0 / FRAME]);
}
