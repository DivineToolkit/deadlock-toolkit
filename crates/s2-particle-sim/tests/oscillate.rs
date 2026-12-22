//! The oscillators in a running system.

mod common;

use common::*;
use s2_particle_sim::{math, Attribute, Sim};

fn system(operator: s2_kv3::Node) -> Sim {
    let effect = effect(vec![("m_flConstantLifespan", num(4.0)), ("m_Emitters", arr(vec![burst(5.0)])), ("m_Operators", arr(vec![operator]))]);
    let mut s = sim(&effect, 5);
    s.step(FRAME);
    s.step(FRAME);
    s
}

/// What a particle's draws of `k` give between `min` and `max`, for the only operator of its effect.
fn drawn(s: &Sim, i: usize, k: i32, min: f32, max: f32) -> f32 {
    s.random().at(s.random().seed() + s.particles().int(Attribute::ID, i) + k) * (max - min) + min
}

// 1CA026 to 1CA1C4
#[test]
fn a_scalar_wave_takes_its_numbers_by_the_particle_id() {
    let op = class(
        "C_OP_OscillateScalar",
        vec![
            ("m_nField", int(Attribute::RADIUS.index() as i64)),
            ("m_RateMin", num(10.0)),
            ("m_RateMax", num(20.0)),
            ("m_FrequencyMin", num(1.0)),
            ("m_FrequencyMax", num(3.0)),
            ("m_flStartTime_min", num(0.0)),
            ("m_flStartTime_max", num(0.0)),
            ("m_flEndTime_min", num(1.0)),
            ("m_flEndTime_max", num(1.0)),
            ("m_bProportional", s2_kv3::Node::new(s2_kv3::WireType::False, s2_kv3::Val::None)),
            ("m_flOscMult", num(2.0)),
            ("m_flOscAdd", num(0.5)),
        ],
    );
    let s = system(op);
    for i in 0..s.count() {
        let (frequency, rate) = (drawn(&s, i, 0, 1.0, 3.0), drawn(&s, i, 1, 10.0, 20.0));
        let mut want = 5.0;
        for time in [FRAME, FRAME + FRAME] {
            want += math::wave(frequency * (2.0 * time + 0.5)) * rate * FRAME;
        }
        let got = s.particles().float(Attribute::RADIUS, i);
        assert!((got - want).abs() < 1e-4, "{i}: {got} {want}");
    }
}

// 1CAAF9 to 1CAE2D
#[test]
fn a_vector_wave_takes_a_number_for_each_part_by_the_particle_id() {
    let op = class(
        "C_OP_OscillateVector",
        vec![
            ("m_nField", int(Attribute::TINT.index() as i64)),
            ("m_RateMin", nums(&[-1.0, -2.0, -3.0])),
            ("m_RateMax", nums(&[1.0, 2.0, 3.0])),
            ("m_FrequencyMin", nums(&[1.0, 1.0, 1.0])),
            ("m_FrequencyMax", nums(&[2.0, 3.0, 4.0])),
            ("m_bProportional", s2_kv3::Node::new(s2_kv3::WireType::False, s2_kv3::Val::None)),
        ],
    );
    let s = system(op);
    for i in 0..s.count() {
        let tint = s.particles().vector(Attribute::TINT, i);
        let draws = [(8, 3), (12, 7), (15, 9)];
        for (k, (of_frequency, of_rate)) in draws.into_iter().enumerate() {
            let most = (k + 2) as f32;
            let (frequency, rate) = (drawn(&s, i, of_frequency, 1.0, most), drawn(&s, i, of_rate, -(k as f32 + 1.0), k as f32 + 1.0));
            let mut want: f32 = 1.0;
            for time in [FRAME, FRAME + FRAME] {
                // The defaults: twice the time and a half.
                want = (want + math::wave(frequency * (2.0 * time + 0.5)) * (rate * FRAME)).clamp(0.0, 1.0);
            }
            assert!((tint[k] - want).abs() < 1e-4, "{i} {k}: {} {want}", tint[k]);
        }
    }
}
