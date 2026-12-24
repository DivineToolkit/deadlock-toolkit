//! `C_OP_RenderCables`: the scale of the alpha and the repeats by path.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::{CableBatch, DrawList};
use s2_particle_sim::Attribute;

fn draw(fields: Vec<(&str, Node)>) -> CableBatch {
    let e = effect(vec![
        ("m_Emitters", arr(vec![burst(4.0)])),
        ("m_Initializers", arr(vec![class("C_INIT_CreateWithinSphereTransform", vec![("m_fRadiusMax", num(9.0))]), init(Attribute::ALPHA, num(1.0))])),
        ("m_Renderers", arr(vec![class("C_OP_RenderCables", fields)])),
    ]);
    let mut sim = sim(&e, 1);
    sim.step(FRAME);
    let mut list = DrawList::default();
    sim.draw(&mut list);
    list.cables.pop().unwrap_or_default()
}

// As with ropes: cut to a byte with the scale (102), then scaled once more and rounded.
#[test]
fn the_alpha_scale_counts_twice() {
    let batch = draw(vec![("m_flAlphaScale", num(0.4))]);
    assert_eq!(batch.records.len(), 3);
    assert!(batch.records.iter().all(|r| r.colors.map(|c| c[3]) == [41; 2]), "{:?}", batch.records);
}

// `C8620`: by path the repeats are divided by one part more than particles with caps, one fewer without.
#[test]
fn repeats_by_path_are_shared_among_the_parts() {
    for (caps, parts) in [(false, 3.0), (true, 5.0)] {
        let caps = if caps { vec![("m_bDrawCableCaps", yes())] } else { vec![] };
        let fields = [vec![("m_nTextureRepetitionMode", s("TEXTURE_REPETITION_PATH")), ("m_flTextureRepeatsPerSegment", num(15.0))], caps].concat();
        assert_eq!(draw(fields).params.repeats[1], 15.0 / parts);
    }
}
