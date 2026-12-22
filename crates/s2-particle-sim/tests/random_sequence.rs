//! `C_INIT_RandomSequence` in a running system.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::{Attribute, Sim, Tables};

const SEED: u32 = 100;

fn run(count: f64, fields: Vec<(&str, Node)>) -> Sim {
    let init = class("C_INIT_RandomSequence", fields);
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(count)])), ("m_Initializers", arr(vec![init]))]), SEED);
    sim.step(FRAME);
    sim
}

fn range(min: i64, max: i64) -> Vec<(&'static str, Node)> {
    vec![("m_nSequenceMin", int(min)), ("m_nSequenceMax", int(max))]
}

fn entry(sequence: i64, weight: f64) -> Node {
    obj(vec![("m_nSequence", int(sequence)), ("m_flRelativeWeight", num(weight))])
}

fn list() -> (&'static str, Node) {
    ("m_WeightedList", arr(vec![entry(5, 1.0), entry(7, 3.0)]))
}

fn sequences(sim: &Sim) -> Vec<f32> {
    sim.floats(Attribute::SEQUENCE)
}

fn draw(query: i32) -> f32 {
    Tables::substitute().random(SEED as i32 + query)
}

// 146330: min + trunc(count * draw).
#[test]
fn one_draw_per_particle_picks_from_the_range() {
    let sim = run(20.0, range(3, 6));
    let expected: Vec<f32> = (0..20).map(|i| (3 + (4.0 * draw(i)) as i32) as f32).collect();
    assert_eq!(sequences(&sim), expected);
    assert_eq!(sim.random().queries(), 20);
}

#[test]
fn without_fields_it_is_sequence_zero() {
    let sim = run(3.0, vec![]);
    assert_eq!((sequences(&sim), sim.random().queries()), (vec![0.0; 3], 3));
}

// 146489
#[test]
fn in_order_it_goes_round_without_draws() {
    let mut fields = range(2, 4);
    fields.push(("m_bLinear", yes()));
    let sim = run(7.0, fields);
    assert_eq!(sequences(&sim), [2.0, 3.0, 4.0, 2.0, 3.0, 4.0, 2.0]);
    assert_eq!(sim.random().queries(), 0);
}

// 146420: the top number changes places with a drawn one, then the next below.
#[test]
fn shuffled_numbers_all_come_before_any_comes_again() {
    let mut fields = range(0, 3);
    fields.push(("m_bShuffle", yes()));
    let sim = run(8.0, fields);
    let mut order = [0.0, 1.0, 2.0, 3.0];
    let mut expected = vec![];
    let mut query = 0;
    for _ in 0..2 {
        for top in [3, 2, 1] {
            order.swap(top, ((top + 1) as f32 * draw(query)) as usize);
            query += 1;
        }
        expected.extend(order);
    }
    assert_eq!(sequences(&sim), expected);
    assert_eq!(sim.random().queries(), 6);
}

// 146225: the draw times the sum of the weights, walked down the list.
#[test]
fn a_list_picks_by_weight() {
    let sim = run(20.0, vec![list()]);
    let expected: Vec<f32> = (0..20).map(|i| if 4.0 * draw(i) < 1.0 { 5.0 } else { 7.0 }).collect();
    assert_eq!(sequences(&sim), expected);
    assert_eq!(sim.random().queries(), 20);
}

// The cursor starts at 5, past the sum 4, which ends on the last entry; then 0, 1, 2, 3 and 0 again.
#[test]
fn a_list_in_order_walks_the_weights() {
    let sim = run(6.0, vec![list(), ("m_bLinear", yes())]);
    assert_eq!(sequences(&sim), [7.0, 5.0, 7.0, 7.0, 7.0, 5.0]);
    assert_eq!(sim.random().queries(), 0);
}

#[test]
fn a_list_without_weight_gives_zero_and_draws_nothing() {
    let sim = run(2.0, vec![("m_WeightedList", arr(vec![entry(5, 0.0)]))]);
    assert_eq!((sequences(&sim), sim.random().queries()), (vec![0.0; 2], 0));
}

// 146060: the engine shuffles when it makes the system, and a restart leaves the numbers and the place in them alone.
#[test]
fn the_shuffle_comes_with_the_effect_and_outlives_a_restart() {
    let mut fields = range(0, 3);
    fields.push(("m_bShuffle", yes()));
    let file = effect(vec![("m_Emitters", arr(vec![burst(2.0)])), ("m_Initializers", arr(vec![class("C_INIT_RandomSequence", fields)]))]);
    assert!(reasons(&file).is_empty());
    let mut sim = sim(&file, SEED);
    assert_eq!(sim.random().queries(), 3);
    sim.step(FRAME);
    let mut all = sequences(&sim);
    sim.restart();
    sim.step(FRAME);
    assert_eq!(sim.random().queries(), 3);
    all.extend(sequences(&sim));
    all.sort_by(f32::total_cmp);
    assert_eq!(all, [0.0, 1.0, 2.0, 3.0]);
}
