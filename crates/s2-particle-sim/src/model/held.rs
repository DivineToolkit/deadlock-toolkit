//! Control points that go with the models a system draws, one particle each.

use std::sync::Arc;

use super::{Given, HitboxInput, ModelShape, Pose};
use crate::attribute::Attribute;
use crate::draw::{DrawCx, ModelRecord, ModelSettings, RendererSettings};
use crate::op::{Role, StepCx};
use crate::point::{ControlPoint, POINTS};
use crate::program::Program;
use crate::step::Sim;

/// A control point on the model of a particle, as it stands after a step; see [`Sim::step_with`].
#[derive(Debug)]
#[non_exhaustive]
pub struct HeldPoint<'a> {
    pub point: usize,
    /// The system that draws the model, by its place in [`Effect::systems`](crate::Effect::systems).
    pub system: usize,
    /// The renderer's position in `m_Renderers`.
    pub renderer: usize,
    pub settings: &'a ModelSettings,
    /// Which model it is, where it stands and what it plays.
    pub record: ModelRecord,
    /// The attachment that the point goes to; without one it is where the particle is.
    pub attachment: Option<&'a str>,
}

/// The model of a [`HeldPoint`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct HeldModel {
    pub shape: Arc<ModelShape>,
    pub pose: Arc<Pose>,
    /// Where the attachment is; `None` when the model has none of that name, and the point stays.
    pub attachment: Option<ControlPoint>,
}

impl HeldModel {
    pub fn new(shape: Arc<ModelShape>, pose: Arc<Pose>) -> HeldModel {
        HeldModel { shape, pose, attachment: None }
    }

    #[must_use]
    pub fn with_attachment(mut self, at: ControlPoint) -> HeldModel {
        self.attachment = Some(at);
        self
    }
}

/// Knows the models that an effect draws; asked after every step.
pub type DrawnModels<'a> = dyn FnMut(&HeldPoint<'_>) -> Option<HeldModel> + 'a;

/// What an operator wants of the model a point is on (`1E0DF0`).
#[derive(Debug, Clone, PartialEq)]
#[doc(hidden)]
pub struct Hold {
    pub attachment: Option<String>,
    pub hitbox_set: String,
    /// The bones instead of hitboxes.
    pub bones: bool,
}

/// A point on the model of the particle with this id.
#[derive(Debug, Clone)]
struct HeldAt {
    point: usize,
    id: i32,
    hold: Arc<Hold>,
    /// Whether anybody ever gave a model for it.
    answered: bool,
}

/// The points on particles of one system.
#[derive(Debug, Clone, Default)]
pub(crate) struct Held {
    points: Vec<HeldAt>,
    /// Whether a model was asked for in vain.
    pub(crate) unanswered: bool,
}

impl StepCx {
    /// Lets a control point go with the model of a particle, here and below, until it gets another (`1E0EC0`).
    pub fn hold_point(&mut self, point: usize, particle: usize, hold: &Arc<Hold>) {
        if point >= POINTS || particle >= self.particles.len() {
            return;
        }
        let points = &mut self.held.points;
        let at = points.partition_point(|p| p.point < point);
        let new = HeldAt { point, id: self.particles.int(Attribute::ID, particle), hold: Arc::clone(hold), answered: false };
        match points.get_mut(at).filter(|p| p.point == point) {
            Some(old) => *old = HeldAt { answered: old.answered, ..new },
            None => points.insert(at, new),
        }
    }

    fn give(&mut self, point: usize, given: &Given) {
        self.each_child(|c| {
            c.cx.give(point, given);
            if let Some(at) = c.cx.models.at(point) {
                at.given = Some(given.clone());
            }
        });
    }
}

impl Sim {
    /// Puts the held points on the models this step left (`2E95D0`).
    pub(crate) fn hold(&mut self, program: &Program, models: &mut DrawnModels<'_>) {
        if self.cx.held.points.is_empty() {
            return;
        }
        let mut points = std::mem::take(&mut self.cx.held.points);
        for at in &points {
            let Some(own) = self.cx.models.at(at.point) else { continue };
            let (model, pose) = (own.model.clone(), own.pose.clone());
            self.cx.give(at.point, &Given::Unasked { model, pose, or_bounds: program.definition.hitboxes_or_bounds });
            if !at.answered {
                // The systems below know no model here but the drawn one (`4F400`).
                self.cx.each_child(|c| _ = c.set_model(at.point, None));
            }
        }
        for (k, f) in program.list(s2_particle::List::Renderers) {
            let Some(Role::Renderer(r)) = f.built.as_ref().map(|b| &b.role) else { continue };
            let RendererSettings::Model(settings) = r.settings() else { continue };
            let mut random = self.cx.random.clone();
            let mut cx = DrawCx::new(&self.cx, &mut random);
            if f.gate.strength(&mut cx).is_none() {
                continue;
            }
            let ids: Vec<i32> = (0..self.cx.particles.len()).map(|i| self.cx.particles.int(Attribute::ID, i)).collect();
            let Some(state) = self.states.get(k) else { continue };
            let records = r.models_with(state, &mut cx);
            for (i, record) in records {
                for at in points.iter_mut().filter(|at| ids.get(i) == Some(&at.id)) {
                    let attachment = at.hold.attachment.as_deref();
                    let asked = HeldPoint { point: at.point, system: self.system(), renderer: f.index, settings: &settings, record, attachment };
                    match models(&asked) {
                        Some(model) => {
                            at.answered = true;
                            self.put_on(program, at.point, &at.hold, model);
                        }
                        None => self.cx.held.unanswered = true,
                    }
                }
            }
        }
        self.cx.held.points = points;
    }

    fn put_on(&mut self, program: &Program, point: usize, hold: &Hold, model: HeldModel) {
        self.set_model(point, Some(model.shape));
        self.set_pose(point, model.pose);
        let input = HitboxInput { point: Some(point), set: hold.hitbox_set.clone(), bones: hold.bones, or_bounds: program.definition.hitboxes_or_bounds };
        // The children take these, whatever they ask for (`4EB80`).
        if let Some(h) = self.cx.hitboxes(&input, false) {
            self.cx.give(point, &Given::Boxes(h.now));
        }
        if let Some(at) = model.attachment {
            self.cx.set_point(point, at);
        }
    }
}
