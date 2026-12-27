//! What a sprite's record takes from the renderer.

mod common;

use common::*;
use s2_kv3::Node;
use s2_particle_sim::draw::{DrawList, SpriteRecord};
use s2_particle_sim::Attribute;

fn sprite(fields: Vec<(&str, Node)>) -> SpriteRecord {
    let tint = class("C_INIT_RandomColor", vec![("m_ColorMin", ints(&[200, 100, 50])), ("m_ColorMax", ints(&[200, 100, 50]))]);
    let inits = arr(vec![tint, init(Attribute::YAW, num(90.0))]);
    let renderers = arr(vec![class("C_OP_RenderSprites", fields)]);
    let mut sim = sim(&effect(vec![("m_Emitters", arr(vec![burst(1.0)])), ("m_Initializers", inits), ("m_Renderers", renderers)]), 1);
    sim.step(FRAME);
    let mut list = DrawList::default();
    sim.draw(&mut list);
    list.sprites[0].records[0]
}

// 2D4710
#[test]
fn a_sprite_blends_its_colour() {
    let blend = |kind| sprite(vec![("m_vecColorScale", nums(&[0.5, 0.2, 1.0])), ("m_nColorBlendType", s(kind))]).color;
    assert_eq!(blend("PARTICLE_COLOR_BLEND_MULTIPLY")[..3], [100, 20, 50]);
    assert_eq!(blend("PARTICLE_COLOR_BLEND_ADD")[..3], [255, 151, 255]);
}

// 2D5434
#[test]
fn a_sprite_on_its_normal_has_no_yaw_unless_asked() {
    let normal = || ("m_nOrientationType", s("PARTICLE_ORIENTATION_ALIGN_TO_PARTICLE_NORMAL"));
    let [plain, on_normal, asked] = [vec![], vec![normal()], vec![normal(), ("m_bUseYawWithNormalAligned", yes())]].map(|f| sprite(f).yaw);
    assert!(plain != 0.0);
    assert_eq!([on_normal, asked], [0.0, plain]);
}
