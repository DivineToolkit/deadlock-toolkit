//! What a renderer hands to the page that draws: fixed settings once, values and one record per particle each frame.

mod record;
mod sprite;
mod strip;

pub use record::{Scales, SpriteRecord, RECORD_LEN};
pub use sprite::{Animation, BlendMode, Feathering, Orientation, Sort, SpriteBatch, SpriteParams, SpriteSettings, SpriteTexture, TextureParams};
pub use strip::{StripBatch, StripPoint, StripRecord, StripSettings, StripTexture, STRIP_LEN};

use crate::attribute::Attribute;
use crate::math::Vec3;
use crate::op::StepCx;
use crate::point::ControlPoints;
use crate::random::Random;
use crate::step::Time;
use crate::store::{Cell, Particles};
use crate::value::{Now, Scope, Span};

/// What does not change while an effect plays.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum RendererSettings {
    Sprite(SpriteSettings),
    Strip(StripSettings),
}

/// One frame of one system. Reuse it: its buffers are kept.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DrawList {
    pub sprites: Vec<SpriteBatch>,
    /// Ropes and trails. Between a system's sprites and strips the smaller `renderer` is drawn first.
    pub strips: Vec<StripBatch>,
}

/// What a renderer reads.
pub struct DrawCx<'a> {
    particles: &'a Particles,
    points: &'a ControlPoints,
    time: Time,
    pub random: &'a mut Random,
    /// How far the frame is into a last step that ran past it.
    between: Option<f32>,
}

impl<'a> DrawCx<'a> {
    pub(crate) fn new(cx: &'a StepCx, random: &'a mut Random) -> Self {
        let (particles, time) = (&cx.particles, cx.time);
        let ran_past = particles.before(Attribute::POSITION, 0).is_some() && time.current > time.target && time.target >= time.previous;
        let between = ran_past.then(|| (time.target - time.previous) / (time.current - time.previous));
        DrawCx { particles, points: &cx.points, time, random, between }
    }

    pub fn particles(&self) -> &Particles {
        self.particles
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
        Now { particles: self.particles, points: self.points, time: &self.time, random: self.random, span: Span::default() }
    }

    fn random(&mut self) -> &mut Random {
        self.random
    }
}
