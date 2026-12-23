//! What a renderer of ropes or trails can count on.

mod common;

use common::*;
use s2_particle_sim::draw::{
    Animation, BlendMode, DrawCx, DrawList, Feathering, Orientation, RendererSettings, Sort, StripBatch, StripPoint, StripRecord, StripSettings, StripTexture,
};
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::Options;

static ROPES: ClassDef = ClassDef { name: "C_OP_RenderRopes", list: List::Renderers, engine: &[], notes: &[], build };

struct Ropes;

fn build(_: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::renderer(Ropes))
}

impl Renderer for Ropes {
    type Batch = StripBatch;
    /// Frames, and the last one's particles.
    type State = (u32, usize);

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), ..Access::default() }
    }

    fn settings(&self) -> StripSettings {
        StripSettings {
            alpha_reference: None,
            blend: BlendMode::Alpha,
            orientation: Orientation::ScreenAligned,
            sort: Sort::CreationTime,
            textures: Vec::new(),
            gamma_correct_colors: true,
            animation: Animation::FixedRate,
            animation_rate: 0.1,
            animate_in_fps: false,
            blend_frames: true,
            start_fade_dot: 1.0,
            end_fade_dot: 2.0,
            feathering: Feathering::Off,
            disable_depth_test: false,
            limits_size: false,
            clamp_v: false,
            texture: StripTexture::Along,
            steps: [1, 128],
            step_scale: 1.0,
        }
    }

    fn remember(&self, state: &mut (u32, usize), cx: &mut DrawCx<'_>) {
        *state = (state.0 + 1, cx.particles().len());
    }

    fn draw(&self, state: &(u32, usize), cx: &mut DrawCx<'_>, out: &mut StripBatch) {
        out.v = [state.0 as f32, state.1 as f32];
        for i in 1..cx.particles().len() {
            let points = [i - 1, i - 1, i, i].map(|i| StripPoint { position: cx.vector(Attribute::POSITION, i), radius: 1.0 });
            out.records.push(StripRecord { points, sequence: 2.0, ..StripRecord::default() });
        }
    }
}

#[test]
fn strips_and_sprites_share_a_list() {
    let sprites = || class("C_OP_RenderSprites", vec![]);
    let ropes = class("C_OP_RenderRopes", vec![]);
    let off = class("C_OP_RenderRopes", vec![("m_flOpStrength", num(0.0))]);
    let stream = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(60.0))]);
    let e = effect(vec![("m_Emitters", arr(vec![stream])), ("m_Renderers", arr(vec![sprites(), ropes, sprites(), off]))]);
    let mut sim = play_class(&vec![("root", e)], &ROPES, Options::seeded(1));
    let settings: Vec<_> = sim.program().renderers().map(|(i, s)| (i, matches!(s, RendererSettings::Strip(_)))).collect();
    assert_eq!(settings, [(0, false), (1, true), (2, false), (3, true)]);

    let mut list = DrawList::default();
    (0..4).for_each(|_| _ = sim.step(FRAME));
    sim.draw(&mut list);
    let copy = sim.clone();
    // Drawing twice changes nothing, nor does the list's past.
    let first = list.clone();
    sim.draw(&mut list);
    assert_eq!(list, first);
    assert_eq!(list.sprites.iter().map(|b| b.renderer).collect::<Vec<_>>(), [0, 2]);
    assert_eq!(list.strips.iter().map(|b| (b.renderer, b.records.len())).collect::<Vec<_>>(), [(1, sim.count() - 1)]);
    assert_eq!(list.strips[0].particles, sim.count());
    assert_eq!(list.strips[0].v, [4.0, sim.count() as f32]);
    let mut bytes = Vec::new();
    list.strips[0].write(&mut bytes);
    assert_eq!(bytes.len(), 148 * (sim.count() - 1));
    list.strips[0].map_sequences(&[4, 5, 6]);
    assert_eq!(list.strips[0].records[0].sequence, 6.0);

    // Its memory goes along with a copy and starts anew with the effect.
    copy.draw(&mut list);
    assert_eq!(list, first);
    sim.restart();
    sim.step(FRAME);
    sim.draw(&mut list);
    assert_eq!(list.strips[0].v[0], 1.0);
}
