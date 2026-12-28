//! What a renderer hands to the page that draws: fixed settings once, values and one record per particle each frame.

mod beam;
mod blob;
mod cable;
mod lamp;
mod light;
mod look;
mod model;
mod nothing;
mod omni;
mod projected;
mod record;
mod seeds;
mod seen;
mod shake;
mod sprite;
mod status;
mod strip;

pub use beam::{BeamBatch, BeamRecord, BeamSettings};
pub use blob::{BlobBatch, BlobSettings};
pub use cable::{CableBatch, CableParams, CableSettings};
pub use lamp::falloff_curve;
#[doc(hidden)]
pub use lamp::{facing, linear, reach, shine, LightSlots, IN_FOG};
pub use light::{Falloff, LightBatch, LightKind, LightParams, LightRecord, LightSettings, LIGHT_LEN};
#[doc(hidden)]
pub use look::Look;
pub use model::{Meshes, ModelBatch, ModelRecord, ModelSettings, MODEL_LEN};
#[doc(hidden)]
pub use nothing::Nothing;
pub use omni::{OmniBatch, OmniRecord, OmniSettings, OMNI_LEN};
pub use projected::{ProjectedBatch, ProjectedRecord, ProjectedSettings, PROJECTED_LEN};
#[doc(hidden)]
pub use record::{scaled, tinted, Scales};
pub use record::{SpriteRecord, RECORD_LEN};
pub use seeds::{FactorSeeds, FACTOR_SEEDS, REFERENCE_SEEDS, SHEET_RATE_SEEDS};
#[doc(hidden)]
pub use seen::Seen;
pub use shake::{ShakeBatch, ShakeRecord, ShakeSettings};
pub use sprite::{
    AlphaReference, Animation, BlendMode, Factor, Feathering, MotionVectors, NormalMap, Orientation, Outline, Refraction, SoftEdges, Sort, SpriteBatch,
    SpriteParams, SpriteSettings, SpriteTexture, TextureFactors, TextureParams,
};
pub use status::{StatusBatch, StatusSettings};
pub use strip::{StripBatch, StripPoint, StripRecord, StripSettings, StripTexture, STRIP_LEN};

use crate::attribute::Attribute;
use crate::gate::Gate;
use crate::math::{Reciprocal, Vec3};
use crate::model::{ModelSequence, Models};
use crate::op::StepCx;
use crate::point::ControlPoints;
use crate::random::Random;
use crate::step::Time;
use crate::store::{Cell, Particles};
use crate::value::{Now, Scope, Span};
use crate::world::{View, World};

/// What does not change while an effect plays.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum RendererSettings {
    Sprite(SpriteSettings),
    Strip(StripSettings),
    Cable(CableSettings),
    Model(ModelSettings),
    Projected(ProjectedSettings),
    Light(LightSettings),
    Omni(OmniSettings),
    Status(StatusSettings),
    Shake(ShakeSettings),
    Beam(BeamSettings),
    Blob(BlobSettings),
    /// It draws nothing. It may change the particles once a frame was shown.
    Nothing,
}

/// One frame of one system. Reuse it: its buffers are kept.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct DrawList {
    pub sprites: Vec<SpriteBatch>,
    /// Ropes and trails. Between a system's sprites and strips the smaller `renderer` is drawn first.
    pub strips: Vec<StripBatch>,
    /// Opaque tubes.
    pub cables: Vec<CableBatch>,
    /// The scene draws these with its own models.
    pub models: Vec<ModelBatch>,
    pub projected: Vec<ProjectedBatch>,
    pub lights: Vec<LightBatch>,
    pub omni: Vec<OmniBatch>,
    /// For the materials of the model the effect is on.
    pub statuses: Vec<StatusBatch>,
    /// For the camera.
    pub shakes: Vec<ShakeBatch>,
    pub beams: Vec<BeamBatch>,
    pub blobs: Vec<BlobBatch>,
    nothing: Vec<Nothing>,
}

/// What one renderer fills in for one frame: one kind of [`DrawList`]'s batches.
#[doc(hidden)]
pub trait Batch: Default + 'static {
    /// What does not change while an effect plays.
    type Settings: Into<RendererSettings>;

    fn of(list: &mut DrawList) -> &mut Vec<Self>;

    /// Empties it for the renderer at this position, in a system of so many particles, and keeps its buffers.
    fn reset(&mut self, renderer: usize, particles: usize);
}

fn put(out: &mut Vec<u8>, v: &[f32]) {
    v.iter().for_each(|v| out.extend(v.to_le_bytes()));
}

/// What a renderer reads.
#[doc(hidden)]
pub struct DrawCx<'a> {
    particles: &'a Particles,
    points: &'a ControlPoints,
    models: &'a Models,
    world: &'a dyn World,
    time: Time,
    pub random: &'a mut Random,
    pub reciprocal: Reciprocal,
    /// How far the frame is into a last step that ran past it.
    between: Option<f32>,
    pub(crate) gate: Option<&'a Gate>,
    /// Where inputs start to read.
    pub first: usize,
    /// Where they are asked for no more, though they draw random numbers for all behind too.
    pub last: usize,
    /// Where float inputs end and draw no more; past the last particle for all there are.
    pub end: usize,
}

impl<'a> DrawCx<'a> {
    pub(crate) fn new(cx: &'a StepCx, random: &'a mut Random) -> Self {
        let (particles, time) = (&cx.particles, cx.time);
        let ran_past = particles.before(Attribute::POSITION, 0).is_some() && time.current > time.target && time.target >= time.previous;
        let between = ran_past.then(|| (time.target - time.previous) / (time.current - time.previous));
        DrawCx {
            particles,
            points: &cx.points,
            models: &cx.models,
            world: &*cx.world,
            time,
            random,
            reciprocal: cx.reciprocal,
            between,
            gate: None,
            first: 0,
            last: usize::MAX,
            end: usize::MAX,
        }
    }

    /// Evaluates the strength of the function once more, as some do in the step, and says whether it is above 0.
    pub fn is_on_again(&mut self) -> bool {
        self.gate.is_none_or(|gate| gate.strength(self).is_some())
    }

    /// As the last step left them; [`float`](Self::float) and [`vector`](Self::vector) give them at the time shown.
    pub fn particles(&self) -> &Particles {
        self.particles
    }

    /// That of the last step.
    pub fn time(&self) -> &Time {
        &self.time
    }

    /// The box a model has in its own space, if [`Sim::set_model_box`](crate::Sim::set_model_box) told it.
    pub fn model_box(&self, name: &str) -> Option<[Vec3; 2]> {
        self.models.size(name)
    }

    /// What a named light style multiplies a light by at a time; 1 when
    /// [`Sim::set_light_style`](crate::Sim::set_light_style) did not give it.
    pub fn light_style(&self, name: &str, time: f32) -> Vec3 {
        self.models.style(name).map_or([1.0; 3], |s| s.at(time))
    }

    /// The sequences of a model, if [`Sim::set_model_sequences`](crate::Sim::set_model_sequences) told them.
    pub fn model_sequences(&self, name: &str) -> &[ModelSequence] {
        self.models.sequences(name)
    }

    /// Whether [`Sim::set_model_translucent`](crate::Sim::set_model_translucent) said so.
    pub fn is_translucent(&self, name: &str) -> bool {
        self.models.is_translucent(name)
    }

    /// The control points as they are now.
    pub fn points(&self) -> &ControlPoints {
        self.points
    }

    /// See [`World::view`].
    pub fn view(&self) -> View {
        self.world.view()
    }

    /// See [`World::visible_share`].
    pub fn visible_share(&self, at: Vec3, radius: f32) -> f32 {
        self.world.visible_share(at, radius)
    }

    /// Whether a control point has a model.
    pub fn has_model(&self, point: Option<usize>) -> bool {
        self.models.has(point)
    }

    /// Seconds since a particle's birth, at the time shown.
    pub fn age(&self, i: usize) -> f32 {
        let shown = if self.between.is_some() { self.time.target } else { self.time.current };
        shown - self.particles.float(Attribute::CREATION_TIME, i)
    }

    /// Whether the particle exists yet at the time shown.
    pub fn is_born(&self, i: usize) -> bool {
        self.between.is_none() || self.particles.float(Attribute::CREATION_TIME, i) < self.time.previous
    }

    /// The particle as a sprite renderer sends it to the graphics card.
    pub fn record(&self, i: usize, scales: &Scales) -> SpriteRecord {
        record::record(self, i, scales)
    }

    /// An attribute at the time shown (`23710`).
    pub fn float(&self, a: Attribute, i: usize) -> f32 {
        let now = self.particles.float(a, i);
        match (self.between, self.particles.before(a, i)) {
            (Some(t), Some(Cell::Float(old))) => (now - old) * t + old,
            _ => now,
        }
    }

    /// As [`float`](Self::float), for an attribute of three numbers.
    pub fn vector(&self, a: Attribute, i: usize) -> Vec3 {
        let now = self.particles.vector(a, i);
        match (self.between, self.particles.before(a, i)) {
            (Some(t), Some(Cell::Vector(old))) => std::array::from_fn(|k| (now[k] - old[k]) * t + old[k]),
            _ => now,
        }
    }
}

impl Scope for DrawCx<'_> {
    fn now(&self) -> Now<'_> {
        Now {
            particles: self.particles,
            points: self.points,
            time: &self.time,
            random: self.random,
            span: Span { first: self.first, end: self.end, asked: self.last, ..Span::default() },
        }
    }

    fn random(&mut self) -> &mut Random {
        self.random
    }
}
