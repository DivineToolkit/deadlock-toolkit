//! What renderers of models, projections and lights can count on.

mod common;

use std::collections::BTreeMap;

use common::*;
use s2_particle_sim::draw::{
    DrawCx, DrawList, LightBatch, LightKind, LightRecord, LightSettings, ModelBatch, ModelRecord, ModelSettings, ProjectedBatch, ProjectedRecord,
    ProjectedSettings, RendererSettings,
};
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::{Options, Sim};

fn play(def: &'static ClassDef) -> Sim {
    let stream = class("C_OP_ContinuousEmitter", vec![("m_flEmitRate", num(60.0))]);
    let e = effect(vec![("m_Emitters", arr(vec![stream])), ("m_Renderers", arr(vec![class("C_OP_RenderSprites", vec![]), class(def.name, vec![])]))]);
    let mut sim = play_class(&vec![("root", e)], def, Options::seeded(1));
    (0..4).for_each(|_| _ = sim.step(FRAME));
    sim
}

struct Models;

static MODELS: ClassDef = ClassDef { name: "C_OP_RenderModels", list: List::Renderers, engine: &[], notes: &[], build: |_| Ok(Built::renderer(Models)) };

impl Renderer for Models {
    type Batch = ModelBatch;
    /// The model each particle got when it was first seen.
    type State = BTreeMap<i32, i32>;

    fn access(&self) -> Access {
        Access { reads: Attribute::ID.set(), ..Access::default() }
    }

    fn settings(&self) -> ModelSettings {
        let mut s = ModelSettings::default();
        s.models = vec![Some("a.vmdl".into()), None];
        s.variables = vec!["$ALPHA".into()];
        s
    }

    fn remember(&self, state: &mut Self::State, cx: &mut DrawCx<'_>) {
        for i in 0..cx.particles().len() {
            let next = state.len() as i32;
            state.entry(cx.particles().int(Attribute::ID, i)).or_insert(next);
        }
    }

    fn draw(&self, state: &Self::State, cx: &mut DrawCx<'_>, out: &mut ModelBatch) {
        for i in 0..cx.particles().len() {
            let model = state.get(&cx.particles().int(Attribute::ID, i)).copied().unwrap_or(-1);
            let mut r = ModelRecord::default();
            r.model = model;
            out.records.push(r);
            out.variables.push([1.0; 4]);
        }
    }
}

#[test]
fn a_model_stays_with_its_particle() {
    let sim = play(&MODELS);
    let mut list = DrawList::default();
    sim.draw(&mut list);
    let first = list.clone();
    sim.draw(&mut list);
    assert_eq!(list, first);
    assert_eq!((list.sprites.len(), list.models.len(), list.models[0].renderer), (1, 1, 1));
    assert!(sim.count() > 1);
    assert_eq!(list.models[0].records.iter().map(|r| r.model).collect::<Vec<_>>(), (0..sim.count() as i32).collect::<Vec<_>>());
    assert_eq!(list.models[0].variables.len(), sim.count());
    let settings: Vec<_> = sim.program().renderers().collect();
    assert!(matches!(&settings[1], (1, RendererSettings::Model(s)) if s.models.len() == 2));
}

struct Projected;

static PROJECTED: ClassDef =
    ClassDef { name: "C_OP_RenderProjected", list: List::Renderers, engine: &[], notes: &[], build: |_| Ok(Built::renderer(Projected)) };

impl Renderer for Projected {
    type Batch = ProjectedBatch;
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn settings(&self) -> ProjectedSettings {
        let mut s = ProjectedSettings::default();
        s.flip = true;
        s
    }

    fn draw(&self, (): &(), cx: &mut DrawCx<'_>, out: &mut ProjectedBatch) {
        out.records.resize(cx.particles().len(), ProjectedRecord::default());
    }
}

struct Lights;

static LIGHTS: ClassDef = ClassDef { name: "C_OP_RenderStandardLight", list: List::Renderers, engine: &[], notes: &[], build: |_| Ok(Built::renderer(Lights)) };

impl Renderer for Lights {
    type Batch = LightBatch;
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn settings(&self) -> LightSettings {
        let mut s = LightSettings::default();
        s.kind = LightKind::Fx;
        s
    }

    fn draw(&self, (): &(), cx: &mut DrawCx<'_>, out: &mut LightBatch) {
        out.params.linearity = 1.0;
        out.records.resize(cx.particles().len(), LightRecord::default());
    }
}

#[test]
fn projections_and_lights_have_their_place() {
    let mut list = DrawList::default();
    let sim = play(&PROJECTED);
    sim.draw(&mut list);
    assert_eq!([list.sprites.len(), list.projected.len(), list.lights.len()], [1, 1, 0]);
    assert_eq!((list.projected[0].renderer, list.projected[0].records.len()), (1, sim.count()));
    assert!(matches!(sim.program().renderers().nth(1), Some((1, RendererSettings::Projected(s))) if s.flip));

    // A list from another effect leaves nothing behind.
    let sim = play(&LIGHTS);
    sim.draw(&mut list);
    assert_eq!([list.sprites.len(), list.projected.len(), list.lights.len()], [1, 0, 1]);
    assert_eq!((list.lights[0].params.linearity, list.lights[0].records.len()), (1.0, sim.count()));
    assert!(matches!(sim.program().renderers().nth(1), Some((1, RendererSettings::Light(s))) if s.kind == LightKind::Fx));
}
