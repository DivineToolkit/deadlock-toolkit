//! What a particle function class is to the core: a definition that reads its fields through [`Build`], and one trait
//! per role that runs on a [`StepCx`].

use std::any::Any;
use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use s2_particle::schema::Type;
use s2_particle::typed::{default_node, Color, FloatSource, ObjectRef, Value};
use s2_particle::List;

use crate::attribute::{Attribute, AttributeKind, AttributeSet};
use crate::bounds::Reach;
use crate::draw::{Batch, DrawCx, DrawList, ModelRecord, RendererSettings};
use crate::math::{finite, Reciprocal, Vec3};
use crate::model::{Asks, Held, Models};
use crate::point::ControlPoints;
use crate::program::{Definition, Program};
use crate::random::Random;
use crate::report::Reason;
use crate::slots::Slots;
use crate::snapshot::Snapshots;
use crate::step::{Emitted, Stop, Time};
use crate::store::Particles;
use crate::tree::{Child, Events, Parent};
use crate::value::{texels, AnyTransform, FloatValue, Now, OutputRemap, Scope, Setup, Span, TransformValue, VectorValue};
use crate::world::{Planes, World};

/// Everything a class file needs.
pub mod prelude {
    pub use super::{Access, Build, BuildError, Built, ClassDef, Constraint, Emitter, Force, Initializer, Note, Operator, Renderer, StepCx};
    pub use crate::attribute::{Attribute, AttributeKind, AttributeSet};
    pub use crate::bounds::Reach;
    pub use crate::math::{self, round, truncate, Reciprocal, Vec3};
    pub use crate::model::{HitboxInput, Hitboxes, Pick, Placed, Skin, Tries};
    pub use crate::point::{ControlPoint, Transform};
    pub use crate::random::Random;
    pub use crate::report::Reason;
    pub use crate::step::{Stop, Time};
    pub use crate::store::{Cell, Particles, MAX_PARTICLES, PARENT_GONE};
    pub use crate::tree::{Events, Parent};
    pub use crate::value::OutputRemap;
    pub use crate::value::{AnyTransform, FloatReader, FloatValue, Scope, TransformValue, VectorReader, VectorValue};
    pub use crate::world::{Hit, Ray, WATER};
    pub use s2_particle::List;
    pub use std::ops::Range;
}

/// One particle function class.
#[derive(Debug)]
pub struct ClassDef {
    /// The engine's name.
    pub name: &'static str,
    pub list: List,
    /// Where the class's code is in `particles.dll` build 27545739, relative to the image base.
    pub engine: &'static [u32],
    pub notes: &'static [Note],
    pub build: fn(&mut Build<'_>) -> Result<Built, BuildError>,
}

/// What is known about a class beyond its code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Note {
    /// The result can differ from the game's in the last digits.
    Rounding(&'static str),
    /// Not proven from the engine's code: makes the class approximate.
    Unproven(&'static str),
}

/// The attributes a function touches besides those its inputs read.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Access {
    pub reads: AttributeSet,
    pub writes: AttributeSet,
    /// Read as the value at creation.
    pub initial: AttributeSet,
    /// Stored from creation on although an operator sets it, the class's slot 33.
    pub live: AttributeSet,
    /// Whether removing particles must keep their order.
    pub keep_order: bool,
    /// Whether the parent's particles must have ids, the class's slot 24, bit 8.
    pub parent_ids: bool,
    /// Whether it asks for the [box](StepCx::bounds) round the particles.
    pub bounds: bool,
    /// What a renderer adds to that box behind each particle.
    pub reach: Option<Reach>,
}

/// A program and the memory of its force generators and constraints, by function.
pub(crate) type Lent = (Arc<Program>, Vec<(usize, State)>);

/// What a running function works on.
#[derive(Debug, Clone)]
pub struct StepCx {
    pub particles: Particles,
    pub points: ControlPoints,
    pub time: Time,
    pub random: Random,
    pub reciprocal: Reciprocal,
    /// The light of the scene.
    pub light: [u8; 3],
    /// The clock of the machine in milliseconds.
    pub(crate) clock: f64,
    pub(crate) span: Span,
    pub(crate) batch_number: i32,
    pub(crate) emitted: Emitted,
    pub(crate) pending: AttributeSet,
    pub(crate) killed: Vec<usize>,
    pub(crate) raised: Vec<(Events, Vec<usize>)>,
    /// The force generators and constraints with their memory, lent to the operator that moves the particles.
    pub(crate) lent: Option<Lent>,
    /// Whether the system was stopped and not started again since.
    pub(crate) stopped: bool,
    pub(crate) stop: Option<Stop>,
    pub(crate) restarts: bool,
    /// Whether a function froze the system in this step.
    pub(crate) freezes: bool,
    /// What [`emitters_finished`](StepCx::emitters_finished) answers in this step.
    pub(crate) emitters_done: bool,
    /// The system above, there only while this one runs.
    pub(crate) parent: Option<Box<Parent>>,
    pub(crate) children: Vec<Child>,
    pub(crate) event: Vec<usize>,
    pub(crate) per_event: f32,
    pub(crate) endcap_only: bool,
    pub(crate) from: Option<f32>,
    /// Whether the emitter's gate is to be evaluated before that.
    pub(crate) asks_gate: bool,
    pub(crate) unseen_before_sleep: f32,
    pub(crate) world: Arc<dyn World>,
    /// A sheet was asked for and the world gave no answer.
    pub(crate) untimed: bool,
    /// The topmost system's, with whichever system runs.
    pub(crate) planes: [Planes; 3],
    /// The events a child answers.
    pub(crate) answered: Events,
    pub(crate) models: Models,
    pub(crate) held: Held,
    pub(crate) snapshots: Snapshots,
    pub(crate) bounds: [Vec3; 2],
}

impl StepCx {
    /// The machine's clock at this frame, in whole milliseconds, as the engine reads it; see
    /// [`Options::world_time`](crate::Options::world_time).
    pub fn clock(&self) -> f32 {
        self.clock as i64 as i32 as f32
    }

    /// Sets the time back to `from` once the emitter is done and simulates the system again from there up to now, in steps
    /// of its longest. For [`Emitter::skipped`] and [`Emitter::start`].
    pub fn simulate_from(&mut self, from: f32) {
        self.from = Some(from);
    }

    /// Has the function's gate evaluated before the system is simulated again, as some emitters do for the draws alone.
    pub fn ask_gate(&mut self) {
        self.asks_gate = true;
    }

    /// How long the game leaves the effect unseen before it falls asleep.
    pub fn unseen_before_sleep(&self) -> f32 {
        self.unseen_before_sleep
    }

    /// Emits up to `n` particles born at `time`.
    pub fn create(&mut self, n: usize, time: f32) -> Range<usize> {
        let new = self.particles.create(n);
        for i in new.clone() {
            self.particles.set_float(Attribute::CREATION_TIME, i, time);
        }
        new
    }

    /// Removes a particle once the current operator has ended. Children are told that it was killed.
    pub fn kill(&mut self, i: usize) {
        self.killed.push(i);
    }

    /// Tells the children of an event of a particle once the current operator has ended, before what it kills is
    /// removed. The event raised first is told of first, with all its particles.
    pub fn raise(&mut self, event: Events, i: usize) {
        match self.raised.iter_mut().find(|(e, _)| *e == event) {
            Some((_, particles)) => particles.push(i),
            None => self.raised.push((event, vec![i])),
        }
    }

    /// The same for particles that are told of on their own, after those raised before. [`Events::KILLED`] removes them.
    pub fn raise_all(&mut self, event: Events, particles: Vec<usize>) {
        self.raised.push((event, particles));
    }

    /// Whether a child answers one of these events.
    pub fn answers(&self, events: Events) -> bool {
        self.answered.has_any(events)
    }

    /// Stops the system once the current operator has ended. The rest of the step already runs in the endcap.
    pub fn stop(&mut self, stop: Stop) {
        self.stop = Some(stop);
    }

    /// Makes the functions of the system and of all below it begin anew once the current operator has run, before
    /// [`Operator::restarted`]; time and particles stay (`3FCF0`, mode 0).
    pub fn restart_functions(&mut self) {
        self.restarts = true;
    }

    /// Whether no emitter of this system will emit again, as its pre-emission operators find it (`4C370`).
    pub fn emitters_finished(&self) -> bool {
        self.emitters_done
    }

    /// Whether the system was stopped and not started again since.
    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// The number an initializer counts the first particle it is called for as, where it asks for one: those of earlier
    /// frames, and within a batch the ones before it. What other emitters made this frame is left out, and one by one
    /// every particle gets the same (`A0F50`).
    pub fn batch_number(&self) -> i32 {
        self.batch_number
    }

    /// Whether an initializer still has to set the attribute of the new particles.
    pub fn is_pending(&self, a: Attribute) -> bool {
        self.pending.contains(a)
    }

    /// Seconds since a particle's birth.
    pub fn age(&self, i: usize) -> f32 {
        self.time.current - self.particles.float(Attribute::CREATION_TIME, i)
    }

    /// Runs the system's force generators, each adding to one vector per particle. Only an operator that says it
    /// [takes forces](Operator::takes_forces) gets any.
    pub fn add_forces(&mut self, total: &mut [Vec3]) {
        let Some((program, mut lent)) = self.lent.take() else { return };
        for (i, state) in &mut lent {
            let Some(f) = program.functions.get(*i) else { continue };
            let Some(Role::Force(force)) = f.built.as_ref().map(|b| &b.role) else { continue };
            if let Some(strength) = f.gate.strength(self) {
                force.add_with(state, self, strength, total);
            }
        }
        self.lent = Some((program, lent));
    }

    /// Runs the system's constraints in turn until none moves anything or `passes` are over, and then once each that is
    /// [final](Constraint::is_final). Only for an operator that [takes forces](Operator::takes_forces).
    // `1C51F0`
    pub fn enforce_constraints(&mut self, passes: i32) {
        let Some((program, mut lent)) = self.lent.take() else { return };
        let mut constraints: Vec<_> = lent
            .iter_mut()
            .filter_map(|(i, state)| {
                let f = program.functions.get(*i)?;
                match &f.built.as_ref()?.role {
                    Role::Constraint(c) => Some((f, c, state)),
                    _ => None,
                }
            })
            .collect();
        // One that moved something does not look at it again before another one did.
        let mut settled = vec![false; constraints.len()];
        for _ in 0..passes {
            let mut any = false;
            for (k, (f, c, state)) in constraints.iter_mut().enumerate() {
                if settled.get_mut(k).is_none_or(|s| std::mem::replace(s, true)) || c.last() || f.gate.strength(self).is_none() {
                    continue;
                }
                if c.enforce_with(state, self) {
                    any = true;
                    settled.iter_mut().enumerate().for_each(|(j, s)| *s &= j == k);
                }
            }
            if !any {
                break;
            }
        }
        for (f, c, state) in &mut constraints {
            if c.last() && f.gate.strength(self).is_some() {
                c.enforce_with(state, self);
            }
        }
        drop(constraints);
        self.lent = Some((program, lent));
    }

    /// The box round the particles of the system and of those below it at the end of the last frame, as the engine draws it
    /// round their radius and their trails. Without any its middle is 0. Only for a class that says so in its [`Access`].
    pub fn bounds(&self) -> [Vec3; 2] {
        self.bounds
    }

    /// Whether that box holds anything.
    pub fn has_bounds(&self) -> bool {
        self.bounds != crate::bounds::NOTHING
    }

    /// Whether this step ran past the frame, which only a minimum time step does.
    pub fn ran_past_frame(&self) -> bool {
        let t = &self.time;
        self.particles.before(Attribute::POSITION, 0).is_some() && t.current > t.target && t.target >= t.previous
    }
}

impl Scope for StepCx {
    fn now(&self) -> Now<'_> {
        Now { particles: &self.particles, points: &self.points, time: &self.time, random: &self.random, span: self.span }
    }

    fn random(&mut self) -> &mut Random {
        &mut self.random
    }
}

pub trait Emitter: Send + Sync + 'static {
    type State: Clone + Default + Send + 'static;
    fn access(&self) -> Access;
    /// Creates this step's particles and returns them.
    fn emit(&self, state: &mut Self::State, cx: &mut StepCx, strength: f32) -> Range<usize>;
    /// Whether it will never emit again, the class's slot 37. `faded` once the function's fade out has ended.
    fn finished(&self, state: &Self::State, time: &Time, faded: bool) -> bool;
    /// Ends the emission, the class's slot 36. The gate is not asked. The system is not in the endcap yet.
    fn stop(&self, state: &mut Self::State, cx: &mut StepCx, stop: &Stop);
    /// Takes the emission up again, the class's slot 35; a new system starts without it.
    fn start(&self, state: &mut Self::State, cx: &mut StepCx, infinite_only: bool);
    /// The effect was put at the time `to` before its first frame, the class's slot 38; what the emitter would have made
    /// until then is missing. An emitter before this one may have brought the clock a little further.
    fn skipped(&self, _state: &mut Self::State, _cx: &mut StepCx, _to: f32) {}
    /// What a restart does to its memory, the class's slot 21. One without its own keeps the memory and must say so here.
    fn restart(&self, state: &mut Self::State, _cx: &mut StepCx) {
        *state = Self::State::default();
    }
    /// The events of the parent's particles it answers, the class's slot 13. One that answers any emits only then, once
    /// for each batch in [`StepCx::event`].
    fn events(&self) -> Events {
        Events::NONE
    }
}

/// Every class has a form for single particles, and many have another for groups of four, often with other draws. A
/// batch of 16 or more runs its whole groups through the second form, unless the system has an explicit seed.
pub trait Initializer: Send + Sync + 'static {
    type State: Clone + Default + Send + 'static;
    fn access(&self) -> Access;

    /// Its memory when the effect is created, the class's slot 11; see [`Operator::create`].
    fn create(&self, _random: &mut Random) -> Self::State {
        Self::State::default()
    }

    /// What a restart does to its memory, the class's slot 21. One without its own keeps the memory and must say so here.
    fn restart(&self, state: &mut Self::State, _cx: &mut StepCx) {
        *state = Self::State::default();
    }

    /// The class's slot 34.
    fn run(&self, state: &mut Self::State, cx: &mut StepCx, new: Range<usize>);

    /// The class's slot 35, for the particles from `4 * groups.start` to `4 * groups.end`. Classes without their own go
    /// through [`run`](Initializer::run) (`123B00`).
    fn run_groups(&self, state: &mut Self::State, cx: &mut StepCx, groups: Range<usize>) {
        let all = groups.start * 4..groups.end * 4;
        cx.span.end = all.end;
        self.run(state, cx, all);
    }

    /// The class's slot 23: whether a batch stays whole even with an explicit seed.
    fn stays_whole(&self) -> bool {
        false
    }

    /// The class's slot 18: whether it runs only for particles emitted for an event of the parent.
    fn only_for_events(&self) -> bool {
        false
    }
}

/// A pre-emission operator or an operator.
pub trait Operator: Send + Sync + 'static {
    type State: Clone + Default + Send + 'static;
    fn access(&self) -> Access;
    /// Its memory when the effect is created, the class's slot 11. What this draws comes after the integers of its own
    /// constant random inputs and before those of the next function (`38B80`).
    fn create(&self, _random: &mut Random) -> Self::State {
        Self::State::default()
    }
    /// What else slot 11 does, once the systems below are there: to them or to the control points.
    fn begin(&self, _state: &mut Self::State, _cx: &mut StepCx) {}
    /// What a restart does to its memory, the class's slot 21. One without its own keeps the memory and must say so here.
    fn restart(&self, state: &mut Self::State, _cx: &mut StepCx) {
        *state = Self::State::default();
    }
    /// Most classes go over the blocks of four (the system's +78) and so through [`Particles::lanes`], some over the
    /// particles (+74) and through `len`.
    fn run(&self, state: &mut Self::State, cx: &mut StepCx, strength: f32);
    /// What is left to do when it had the [functions begin anew](StepCx::restart_functions).
    fn restarted(&self, _state: &mut Self::State, _cx: &mut StepCx) {}
    /// Whether it moves the particles as the engine's movement does, with [`StepCx::add_forces`] and
    /// [`StepCx::enforce_constraints`].
    fn takes_forces(&self) -> bool {
        false
    }
}

/// A force generator. It runs when an operator asks for the forces.
pub trait Force: Send + Sync + 'static {
    type State: Clone + Default + Send + 'static;
    fn access(&self) -> Access;
    /// The class's slot 34: adds this force for each particle.
    fn add(&self, state: &mut Self::State, cx: &mut StepCx, strength: f32, total: &mut [Vec3]);
}

/// A constraint, which puts particles back to where they may be. It runs when an operator has moved them.
pub trait Constraint: Send + Sync + 'static {
    type State: Clone + Default + Send + 'static;
    fn access(&self) -> Access;
    /// Its memory when the effect is created, as an [operator](Operator::create) has.
    fn create(&self, _random: &mut Random) -> Self::State {
        Self::State::default()
    }
    /// What a restart does to its memory, as for an [operator](Operator::restart).
    fn restart(&self, state: &mut Self::State, _cx: &mut StepCx) {
        *state = Self::State::default();
    }
    /// The class's slot 35: moves the particles and says whether any place changed, those without a particle in the last
    /// group of four included.
    fn enforce(&self, state: &mut Self::State, cx: &mut StepCx) -> bool;
    /// Whether it runs once, after the others are done with the particles (slot 36).
    fn is_final(&self) -> bool {
        false
    }
}

/// A renderer. Its `Batch` says what it draws: sprites, strips, cables, models, projections or lights.
pub trait Renderer: Send + Sync + 'static {
    type Batch: Batch;
    type State: Clone + Default + Send + 'static;
    fn access(&self) -> Access;
    /// What does not change while the effect plays.
    fn settings(&self) -> <Self::Batch as Batch>::Settings;
    /// Slot 50: particles were made and have their values. It runs whatever the function's strength is.
    fn created(&self, _cx: &mut StepCx, _new: Range<usize>) {}
    /// Keeps what one frame leaves to the next, such as the length a rope lost at its start. The engine does it in slot 37,
    /// where it draws; here it runs once at the end of each frame the caller asks for, so that drawing changes nothing, and
    /// not in frames simulated anew. A restart keeps it.
    fn remember(&self, _state: &mut Self::State, _cx: &mut DrawCx<'_>) {}
    /// Changes the particles by what [`remember`](Self::remember) kept, once the frame was shown: before the next one.
    fn change(&self, _state: &mut Self::State, _particles: &mut Particles) {}
    /// What the class does at the end of every step, also of those simulated anew: slot 48 when `shown`, slot 49 when its
    /// strength is 0. `most` is how many particles the system has had at once.
    fn follow(&self, _state: &mut Self::State, _cx: &mut DrawCx<'_>, _shown: bool, _most: usize) {}
    /// Writes to the particles what [`follow`](Self::follow) left for them, right after it.
    fn mark(&self, _state: &mut Self::State, _particles: &mut Particles) {}
    /// The box round what it has the scene draw.
    fn measure(&self, _state: &Self::State, _particles: &Particles) -> Option<[Vec3; 2]> {
        None
    }
    /// The model of each particle, also of those that are not shown.
    fn models(&self, _state: &Self::State, _cx: &mut DrawCx<'_>) -> Vec<(usize, ModelRecord)> {
        Vec::new()
    }
    /// Fills in this frame's values and records.
    fn draw(&self, state: &Self::State, cx: &mut DrawCx<'_>, out: &mut Self::Batch);
}

pub(crate) trait AnyRenderer: Send + Sync {
    fn new_state(&self) -> State;
    fn settings(&self) -> RendererSettings;
    fn created_with(&self, cx: &mut StepCx, new: Range<usize>);
    /// Whether it has anything to keep.
    fn remembers(&self) -> bool;
    fn remember_with(&self, state: &mut State, cx: &mut DrawCx<'_>);
    fn change_with(&self, state: &mut State, particles: &mut Particles);
    fn follow_with(&self, state: &mut State, cx: &mut DrawCx<'_>, shown: bool, most: usize);
    fn mark_with(&self, state: &mut State, particles: &mut Particles);
    fn measure_with(&self, state: &State, particles: &Particles) -> Option<[Vec3; 2]>;
    fn models_with(&self, state: &State, cx: &mut DrawCx<'_>) -> Vec<(usize, ModelRecord)>;
    /// Adds the batch of the renderer at `index` to `out`, with the buffers of one in `spare`.
    fn draw_with(&self, state: &State, cx: &mut DrawCx<'_>, index: usize, spare: &mut DrawList, out: &mut DrawList);
}

impl<T: Renderer> AnyRenderer for T {
    fn new_state(&self) -> State {
        State::new(T::State::default())
    }

    fn settings(&self) -> RendererSettings {
        Renderer::settings(self).into()
    }

    fn created_with(&self, cx: &mut StepCx, new: Range<usize>) {
        cx.span = Span { first: new.start, end: new.end, ..cx.span };
        self.created(cx, new);
        cx.span = Span::default();
    }

    fn remembers(&self) -> bool {
        std::mem::size_of::<T::State>() != 0
    }

    fn remember_with(&self, state: &mut State, cx: &mut DrawCx<'_>) {
        if let Some(s) = state.get_mut() {
            self.remember(s, cx);
        }
    }

    fn change_with(&self, state: &mut State, particles: &mut Particles) {
        if let Some(s) = state.get_mut() {
            self.change(s, particles);
        }
    }

    fn follow_with(&self, state: &mut State, cx: &mut DrawCx<'_>, shown: bool, most: usize) {
        if let Some(s) = state.get_mut() {
            self.follow(s, cx, shown, most);
        }
    }

    fn mark_with(&self, state: &mut State, particles: &mut Particles) {
        if let Some(s) = state.get_mut() {
            self.mark(s, particles);
        }
    }

    fn measure_with(&self, state: &State, particles: &Particles) -> Option<[Vec3; 2]> {
        self.measure(state.get()?, particles)
    }

    fn models_with(&self, state: &State, cx: &mut DrawCx<'_>) -> Vec<(usize, ModelRecord)> {
        state.get().map(|s| self.models(s, cx)).unwrap_or_default()
    }

    fn draw_with(&self, state: &State, cx: &mut DrawCx<'_>, index: usize, spare: &mut DrawList, out: &mut DrawList) {
        if let Some(s) = state.get() {
            let mut batch = T::Batch::of(spare).pop().unwrap_or_default();
            batch.reset(index, cx.particles().len());
            self.draw(s, cx, &mut batch);
            T::Batch::of(out).push(batch);
        }
    }
}

/// A function's own memory, cloned with the simulation.
pub(crate) trait AnyState: Send {
    fn boxed_clone(&self) -> Box<dyn AnyState>;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: Clone + Send + 'static> AnyState for T {
    fn boxed_clone(&self) -> Box<dyn AnyState> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub(crate) struct State(Box<dyn AnyState>);

impl State {
    pub(crate) fn empty() -> State {
        State::new(())
    }

    fn new<T: Clone + Send + 'static>(state: T) -> State {
        State(Box::new(state))
    }

    fn get<T: 'static>(&self) -> Option<&T> {
        (*self.0).as_any().downcast_ref()
    }

    fn get_mut<T: 'static>(&mut self) -> Option<&mut T> {
        (*self.0).as_any_mut().downcast_mut()
    }
}

impl Clone for State {
    fn clone(&self) -> State {
        State((*self.0).boxed_clone())
    }
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("State")
    }
}

/// The traits without their state type, so that one list can hold every class.
pub(crate) trait AnyEmitter: Send + Sync {
    fn new_state(&self) -> State;
    fn emit_with(&self, state: &mut State, cx: &mut StepCx, strength: f32) -> Range<usize>;
    fn finished_with(&self, state: &State, time: &Time, faded: bool) -> bool;
    fn stop_with(&self, state: &mut State, cx: &mut StepCx, stop: &Stop);
    fn start_with(&self, state: &mut State, cx: &mut StepCx, infinite_only: bool);
    fn skipped_with(&self, state: &mut State, cx: &mut StepCx, to: f32);
    fn restart_with(&self, state: &mut State, cx: &mut StepCx);
    fn answers(&self) -> Events;
}

impl<T: Emitter> AnyEmitter for T {
    fn answers(&self) -> Events {
        self.events()
    }

    fn new_state(&self) -> State {
        State::new(T::State::default())
    }

    fn emit_with(&self, state: &mut State, cx: &mut StepCx, strength: f32) -> Range<usize> {
        let end = cx.particles.len();
        state.get_mut().map_or(end..end, |s| self.emit(s, cx, strength))
    }

    fn finished_with(&self, state: &State, time: &Time, faded: bool) -> bool {
        state.get().is_none_or(|s| self.finished(s, time, faded))
    }

    fn stop_with(&self, state: &mut State, cx: &mut StepCx, stop: &Stop) {
        if let Some(s) = state.get_mut() {
            self.stop(s, cx, stop);
        }
    }

    fn start_with(&self, state: &mut State, cx: &mut StepCx, infinite_only: bool) {
        if let Some(s) = state.get_mut() {
            self.start(s, cx, infinite_only);
        }
    }

    fn skipped_with(&self, state: &mut State, cx: &mut StepCx, to: f32) {
        if let Some(s) = state.get_mut() {
            self.skipped(s, cx, to);
        }
    }

    fn restart_with(&self, state: &mut State, cx: &mut StepCx) {
        if let Some(s) = state.get_mut() {
            self.restart(s, cx);
        }
    }
}

pub(crate) trait AnyInitializer: Send + Sync {
    fn new_state(&self, random: &mut Random) -> State;
    fn restart_with(&self, state: &mut State, cx: &mut StepCx);
    /// Initializes a batch, one particle at a time when `single`.
    fn run_with(&self, state: &mut State, cx: &mut StepCx, new: Range<usize>, single: bool);
    fn waits_for_events(&self) -> bool;
}

/// A batch at least this long is split into groups of four.
const GROUPED: usize = 16;

impl<T: Initializer> AnyInitializer for T {
    fn waits_for_events(&self) -> bool {
        self.only_for_events()
    }

    fn new_state(&self, random: &mut Random) -> State {
        State::new(self.create(random))
    }

    fn restart_with(&self, state: &mut State, cx: &mut StepCx) {
        if let Some(s) = state.get_mut() {
            self.restart(s, cx);
        }
    }

    // `1A551`, `A0F50`
    fn run_with(&self, state: &mut State, cx: &mut StepCx, new: Range<usize>, single: bool) {
        let Some(s) = state.get_mut() else { return };
        let number = cx.span.number;
        let enter = |cx: &mut StepCx, first: usize, end: usize| {
            let past = (first - new.start) as i32;
            cx.span = Span { first, end, number: number.wrapping_add(past), ..Span::default() };
            cx.batch_number = cx.emitted.before.wrapping_add(if single { 0 } else { past });
        };
        let some = |s: &mut T::State, cx: &mut StepCx, some: Range<usize>| {
            enter(cx, some.start, some.end);
            self.run(s, cx, some);
        };
        if single && !self.stays_whole() {
            new.clone().for_each(|i| some(s, cx, i..i + 1));
        } else if new.len() < GROUPED {
            some(s, cx, new.clone());
        } else {
            let groups = new.start.div_ceil(4)..new.end / 4;
            let (first, last) = (groups.start * 4, groups.end * 4);
            if new.start < first {
                some(s, cx, new.start..first);
            }
            enter(cx, first, usize::MAX);
            self.run_groups(s, cx, groups);
            if last < new.end {
                some(s, cx, last..new.end);
            }
        }
        cx.span = Span { number, ..Span::default() };
    }
}

pub(crate) trait AnyOperator: Send + Sync {
    fn forced(&self) -> bool;
    fn new_state(&self, random: &mut Random) -> State;
    fn begin_with(&self, state: &mut State, cx: &mut StepCx);
    fn run_with(&self, state: &mut State, cx: &mut StepCx, strength: f32);
    fn restarted_with(&self, state: &mut State, cx: &mut StepCx);
    fn restart_with(&self, state: &mut State, cx: &mut StepCx);
}

impl<T: Operator> AnyOperator for T {
    fn forced(&self) -> bool {
        self.takes_forces()
    }

    fn new_state(&self, random: &mut Random) -> State {
        State::new(self.create(random))
    }

    fn begin_with(&self, state: &mut State, cx: &mut StepCx) {
        if let Some(s) = state.get_mut() {
            self.begin(s, cx);
        }
    }

    fn restart_with(&self, state: &mut State, cx: &mut StepCx) {
        if let Some(s) = state.get_mut() {
            self.restart(s, cx);
        }
    }

    fn run_with(&self, state: &mut State, cx: &mut StepCx, strength: f32) {
        if let Some(s) = state.get_mut() {
            self.run(s, cx, strength);
        }
    }

    fn restarted_with(&self, state: &mut State, cx: &mut StepCx) {
        if let Some(s) = state.get_mut() {
            self.restarted(s, cx);
        }
    }
}

pub(crate) trait AnyForce: Send + Sync {
    fn new_state(&self) -> State;
    fn add_with(&self, state: &mut State, cx: &mut StepCx, strength: f32, total: &mut [Vec3]);
}

impl<T: Force> AnyForce for T {
    fn new_state(&self) -> State {
        State::new(T::State::default())
    }

    fn add_with(&self, state: &mut State, cx: &mut StepCx, strength: f32, total: &mut [Vec3]) {
        if let Some(s) = state.get_mut() {
            self.add(s, cx, strength, total);
        }
    }
}

pub(crate) trait AnyConstraint: Send + Sync {
    fn last(&self) -> bool;
    fn new_state(&self, random: &mut Random) -> State;
    fn restart_with(&self, state: &mut State, cx: &mut StepCx);
    fn enforce_with(&self, state: &mut State, cx: &mut StepCx) -> bool;
}

impl<T: Constraint> AnyConstraint for T {
    fn last(&self) -> bool {
        self.is_final()
    }

    fn new_state(&self, random: &mut Random) -> State {
        State::new(self.create(random))
    }

    fn restart_with(&self, state: &mut State, cx: &mut StepCx) {
        if let Some(s) = state.get_mut() {
            self.restart(s, cx);
        }
    }

    fn enforce_with(&self, state: &mut State, cx: &mut StepCx) -> bool {
        state.get_mut().is_some_and(|s| self.enforce(s, cx))
    }
}

/// A class with its fields read, ready to run.
pub struct Built {
    pub(crate) access: Access,
    pub(crate) role: Role,
}

pub(crate) enum Role {
    Emitter(Box<dyn AnyEmitter>),
    Initializer(Box<dyn AnyInitializer>),
    Operator(Box<dyn AnyOperator>),
    Renderer(Box<dyn AnyRenderer>),
    Force(Box<dyn AnyForce>),
    Constraint(Box<dyn AnyConstraint>),
}

impl Built {
    pub fn emitter(f: impl Emitter) -> Built {
        Built { access: f.access(), role: Role::Emitter(Box::new(f)) }
    }

    pub fn initializer(f: impl Initializer) -> Built {
        Built { access: f.access(), role: Role::Initializer(Box::new(f)) }
    }

    /// Also for pre-emission operators.
    pub fn operator(f: impl Operator) -> Built {
        Built { access: f.access(), role: Role::Operator(Box::new(f)) }
    }

    pub fn force(f: impl Force) -> Built {
        Built { access: f.access(), role: Role::Force(Box::new(f)) }
    }

    pub fn constraint(f: impl Constraint) -> Built {
        Built { access: f.access(), role: Role::Constraint(Box::new(f)) }
    }

    pub fn renderer(f: impl Renderer) -> Built {
        Built { access: f.access(), role: Role::Renderer(Box::new(f)) }
    }

    pub(crate) fn new_state(&self, random: &mut Random) -> State {
        match &self.role {
            Role::Emitter(f) => f.new_state(),
            Role::Initializer(f) => f.new_state(random),
            Role::Operator(f) => f.new_state(random),
            Role::Renderer(f) => f.new_state(),
            Role::Force(f) => f.new_state(),
            Role::Constraint(f) => f.new_state(random),
        }
    }

    pub(crate) fn begin(&self, state: &mut State, cx: &mut StepCx) {
        if let Role::Operator(f) = &self.role {
            f.begin_with(state, cx);
        }
    }

    pub(crate) fn restart(&self, state: &mut State, cx: &mut StepCx) {
        match &self.role {
            Role::Emitter(f) => f.restart_with(state, cx),
            Role::Initializer(f) => f.restart_with(state, cx),
            Role::Operator(f) => f.restart_with(state, cx),
            // Their slot 21 is empty.
            Role::Renderer(_) => {}
            Role::Force(f) => *state = f.new_state(),
            Role::Constraint(f) => f.restart_with(state, cx),
        }
    }

    pub(crate) fn fits(&self, list: List) -> bool {
        matches!(
            (&self.role, list),
            (Role::Emitter(_), List::Emitters)
                | (Role::Initializer(_), List::Initializers)
                | (Role::Operator(_), List::PreEmission | List::Operators)
                | (Role::Renderer(_), List::Renderers)
                | (Role::Force(_), List::Forces)
                | (Role::Constraint(_), List::Constraints)
        )
    }
}

/// Why a function cannot run at all.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct BuildError(pub Reason);

impl From<s2_particle::typed::ValueError> for BuildError {
    fn from(e: s2_particle::typed::ValueError) -> Self {
        BuildError(Reason::Unreadable(e.to_string()))
    }
}

/// Reads a function's fields and remembers which: a stored field nobody read is reported, never skipped in silence.
#[derive(Debug)]
pub struct Build<'a> {
    object: ObjectRef<'a>,
    definition: &'a Definition,
    /// Where this object is in the function, as a prefix of its fields' paths.
    at: String,
    slots: Rc<Slots>,
    /// How many functions of the system keep a model for each particle.
    pub(crate) models: usize,
    read: BTreeSet<String>,
    pub(crate) setup: Setup,
    pub(crate) reasons: Vec<Reason>,
    pub(crate) before: u32,
    pub(crate) asks: Asks,
}

macro_rules! plain {
    ($(#[$doc:meta])* $name:ident, $or:ident, $variant:ident, $out:ty, $convert:expr) => {
        $(#[$doc])*
        pub fn $name(&mut self, field: &str) -> Result<$out, BuildError> {
            match self.value(field)? {
                Some(Value::$variant(v)) => Ok($convert(v)),
                Some(_) => Err(self.shape(field)),
                None => Err(self.no_default(field)),
            }
        }

        /// The same with the default of a field the class table has none for.
        pub fn $or(&mut self, field: &str, default: $out) -> Result<$out, BuildError> {
            match self.value(field)? {
                Some(Value::$variant(v)) => Ok($convert(v)),
                Some(_) => Err(self.shape(field)),
                None => Ok(default),
            }
        }
    };
}

impl<'a> Build<'a> {
    pub(crate) fn new(object: ObjectRef<'a>, definition: &'a Definition, setup: Setup, slots: Slots, models: usize) -> Self {
        Build {
            object,
            definition,
            at: String::new(),
            slots: Rc::new(slots),
            models,
            read: BTreeSet::new(),
            setup,
            reasons: Vec::new(),
            before: 0,
            asks: Asks::default(),
        }
    }

    /// How many functions of this class that are not disabled come before it in the system.
    pub fn ordinal(&self) -> u32 {
        self.before
    }

    /// The system the function is in.
    pub fn definition(&self) -> &'a Definition {
        self.definition
    }

    pub(crate) fn value(&mut self, field: &str) -> Result<Option<Value>, BuildError> {
        self.read.insert(field.to_owned());
        Ok(self.object.effective(field)?.value().cloned())
    }

    pub(crate) fn shape(&self, field: &str) -> BuildError {
        BuildError(Reason::Unreadable(format!("{field} is of another type")))
    }

    pub(crate) fn no_default(&self, field: &str) -> BuildError {
        BuildError(Reason::Unreadable(format!("{field} is absent and its default is not known")))
    }

    plain!(bool, bool_or, Bool, bool, |v| v);
    plain!(int, int_or, Int, i32, |v| i64::clamp(v, i32::MIN.into(), i32::MAX.into()) as i32);
    plain!(float, float_or, Float, f32, finite);
    plain!(
        /// An enum's number.
        choice,
        choice_or,
        Enum,
        i64,
        |v: s2_particle::typed::EnumValue| v.value
    );
    plain!(vector, vector_or, Vector, Vec3, |v: [f64; 3]| v.map(finite));
    plain!(color, color_or, Color, Color, |v| v);
    plain!(text, text_or, String, String, |v| v);

    /// The field that names an attribute. Pointers and unknown indices cannot run.
    pub fn attribute(&mut self, field: &str) -> Result<Attribute, BuildError> {
        let index = self.int(field)?;
        self.known_attribute(field, index)
    }

    pub fn attribute_or(&mut self, field: &str, default: Attribute) -> Result<Attribute, BuildError> {
        let index = self.int_or(field, default.index() as i32)?;
        self.known_attribute(field, index)
    }

    fn known_attribute(&self, field: &str, index: i32) -> Result<Attribute, BuildError> {
        match Attribute::new(index.into()) {
            Some(a) if !matches!(a.kind(), AttributeKind::Bones | AttributeKind::Opaque) => Ok(a),
            _ => Err(BuildError(Reason::Field { field: format!("{field} = {index}") })),
        }
    }

    pub fn float_input(&mut self, field: &str) -> Result<FloatValue, BuildError> {
        match self.float_or_kind(field)? {
            Some(v) => v.map_err(BuildError),
            None => Err(self.no_default(field)),
        }
    }

    /// Points the setup at the random integers of an input.
    fn at_input(&mut self, field: &str) {
        if let Some(slot) = self.slots.of(&format!("{}{field}", self.at)) {
            self.setup.slot = slot;
        }
    }

    fn checked<T>(&mut self, field: &str, value: Result<T, String>) -> Result<T, Reason> {
        let unproven: BTreeSet<_> = self.setup.unproven.drain(..).collect();
        self.reasons.extend(unproven.into_iter().map(|why| Reason::UnprovenInput { field: field.to_owned(), why }));
        value.map_err(|kind| Reason::Kind { field: field.to_owned(), kind })
    }

    fn float_or_kind(&mut self, field: &str) -> Result<Option<Result<FloatValue, Reason>>, BuildError> {
        match self.value(field)? {
            Some(Value::FloatInput(input)) => {
                self.at_input(field);
                let v = FloatValue::new(&input, &mut self.setup);
                Ok(Some(self.checked(field, v)))
            }
            Some(_) => Err(self.shape(field)),
            None => Ok(None),
        }
    }

    /// For a value the function can do without: `default` stands in when absent, and reported when of a kind not run.
    pub fn float_input_or(&mut self, field: &str, default: f32) -> Result<FloatValue, BuildError> {
        Ok(match self.float_or_kind(field)? {
            Some(Ok(v)) => v,
            Some(Err(reason)) => {
                self.reasons.push(reason);
                default.into()
            }
            None => default.into(),
        })
    }

    /// What a result is passed through; no change when absent.
    pub fn output_remap(&mut self, field: &str) -> Result<OutputRemap, BuildError> {
        match self.value(field)? {
            Some(Value::FloatInput(input)) => {
                // The engine fills ids for a random source here too, though nothing draws.
                if matches!(input.source, FloatSource::Random { .. } | FloatSource::RandomBiased { .. }) {
                    self.setup.reads |= Attribute::ID.set();
                }
                let remap = OutputRemap::new(&input);
                self.checked(field, remap).map_err(BuildError)
            }
            Some(_) => Err(self.shape(field)),
            None => Ok(OutputRemap::default()),
        }
    }

    pub fn vector_input(&mut self, field: &str) -> Result<VectorValue, BuildError> {
        match self.vector_or_kind(field)? {
            Some(v) => v.map_err(BuildError),
            None => Err(self.no_default(field)),
        }
    }

    fn vector_or_kind(&mut self, field: &str) -> Result<Option<Result<VectorValue, Reason>>, BuildError> {
        match self.value(field)? {
            Some(Value::VecInput(input)) => {
                self.at_input(field);
                let v = VectorValue::new(&input, &mut self.setup);
                Ok(Some(self.checked(field, v)))
            }
            Some(_) => Err(self.shape(field)),
            None => Ok(None),
        }
    }

    pub fn vector_input_or(&mut self, field: &str, default: Vec3) -> Result<VectorValue, BuildError> {
        Ok(match self.vector_or_kind(field)? {
            Some(Ok(v)) => v,
            Some(Err(reason)) => {
                self.reasons.push(reason);
                default.into()
            }
            None => default.into(),
        })
    }

    /// Whether a transform input names something at all (`397080`).
    pub fn transform_is_set(&mut self, field: &str) -> Result<bool, BuildError> {
        match self.value(field)? {
            Some(Value::Transform(t)) => Ok(match t.kind.value {
                0 => false,
                1 => !t.name.is_empty(),
                _ => t.control_point >= 0,
            }),
            Some(_) => Err(self.shape(field)),
            None => Ok(false),
        }
    }

    pub fn transform(&mut self, field: &str) -> Result<TransformValue, BuildError> {
        match self.value(field)? {
            Some(Value::Transform(t)) => self.checked(field, TransformValue::new(&t)).map_err(BuildError),
            Some(_) => Err(self.shape(field)),
            None => Err(self.no_default(field)),
        }
    }

    /// The same for a class that asks for the transform as often, and in the same places, as the engine does: a range of
    /// control points draws every time.
    pub fn any_transform(&mut self, field: &str) -> Result<AnyTransform, BuildError> {
        match self.value(field)? {
            Some(Value::Transform(t)) => self.checked(field, AnyTransform::new(&t)).map_err(BuildError),
            Some(_) => Err(self.shape(field)),
            None => Err(self.no_default(field)),
        }
    }

    /// The enabled or disabled objects of a list field, each read by `f` on its own.
    pub fn objects<T>(&mut self, field: &str, mut f: impl FnMut(&mut Build<'a>) -> Result<T, BuildError>) -> Result<Vec<T>, BuildError> {
        self.read.insert(field.to_owned());
        let objects = self.object.objects(field)?;
        objects.into_iter().enumerate().map(|(i, o)| self.nested(o, &format!("{field}[{i}]"), &mut f)).collect()
    }

    /// An embedded object, read by `f`.
    pub fn object<T>(&mut self, field: &str, mut f: impl FnMut(&mut Build<'a>) -> Result<T, BuildError>) -> Result<T, BuildError> {
        self.read.insert(field.to_owned());
        let object = self.object.object(field)?;
        self.nested(object, field, &mut f)
    }

    fn nested<T>(&mut self, object: ObjectRef<'a>, at: &str, f: &mut impl FnMut(&mut Build<'a>) -> Result<T, BuildError>) -> Result<T, BuildError> {
        let mut inner = Build {
            object,
            definition: self.definition,
            at: format!("{}{at}.", self.at),
            slots: Rc::clone(&self.slots),
            models: self.models,
            read: BTreeSet::new(),
            setup: self.setup.clone(),
            reasons: Vec::new(),
            before: self.before,
            asks: std::mem::take(&mut self.asks),
        };
        let out = f(&mut inner).map_err(|e| BuildError(e.0.inside(at)));
        inner.check_unread();
        (self.setup, self.models, self.asks) = (inner.setup, inner.models, inner.asks);
        self.reasons.extend(inner.reasons.into_iter().map(|r| r.inside(at)));
        out
    }

    /// An attribute of its own that keeps the number of a model for each particle. A system has four.
    pub fn model_slot(&mut self) -> Result<Attribute, BuildError> {
        let slot = Attribute::MODELS.get(self.models).copied();
        self.models += 1;
        slot.ok_or_else(|| BuildError(Reason::Field { field: "m_ModelList".to_owned() }))
    }

    /// The name of a texture or other resource; `None` for an empty handle.
    pub fn resource(&mut self, field: &str) -> Result<Option<String>, BuildError> {
        match self.value(field)? {
            Some(Value::Resource(s)) => Ok(Some(s).filter(|s| !s.is_empty())),
            Some(_) => Err(self.shape(field)),
            None => Err(self.no_default(field)),
        }
    }

    /// As [`resource`](Self::resource), for a field that means none when it is absent.
    pub fn resource_or_none(&mut self, field: &str) -> Result<Option<String>, BuildError> {
        Ok(if self.value(field)?.is_some() { self.resource(field)? } else { None })
    }

    /// A list of names.
    pub fn texts(&mut self, field: &str) -> Result<Vec<String>, BuildError> {
        let all = match self.value(field)? {
            Some(Value::List(all)) => all,
            Some(_) => return Err(self.shape(field)),
            None => Vec::new(),
        };
        all.into_iter().map(|v| if let Value::String(s) = v { Ok(s) } else { Err(self.shape(field)) }).collect()
    }

    /// The texture a gradient stands for; one without colours is white.
    pub fn gradient_texels(&mut self, field: &str) -> Result<[[u8; 4]; 64], BuildError> {
        match self.value(field)? {
            Some(Value::Gradient(g)) => Ok(texels(&g)),
            Some(_) => Err(self.shape(field)),
            None => Ok([[255; 4]; 64]),
        }
    }

    /// Whether what a renderer draws hangs on how much of a control point is seen or on the field of view (`2E8BC0`). The
    /// inputs themselves run only for sprites and stay reported elsewhere.
    #[doc(hidden)]
    pub fn is_watched(&self) -> Result<bool, BuildError> {
        let inputs = self.object.object("VisibilityInputs")?;
        let point = inputs.effective("m_nCPin")?.value().is_some_and(|v| matches!(v, Value::Int(p) if *p >= 0));
        Ok(point || inputs.effective("m_flRadiusScaleFOVBase")?.value().is_some_and(|v| matches!(v, Value::Float(f) if *f > 0.0)))
    }

    /// Without a point to watch or a field of view the visibility inputs hold only the camera's bias, which nothing but a
    /// sprite reads (`2D9A40`, `2E0130`; `2E8BC0` keeps it, and no code of that class reads it).
    #[doc(hidden)]
    pub fn ignore_unwatched(&mut self) -> Result<(), BuildError> {
        if !self.is_watched()? {
            self.ignore(&["VisibilityInputs"]);
        }
        Ok(())
    }

    /// Fields that never change what this crate computes.
    pub fn ignore(&mut self, fields: &[&str]) {
        self.read.extend(fields.iter().map(|f| (*f).to_owned()));
    }

    /// Reports the field unless it is absent or false.
    pub fn expect_false(&mut self, field: &str) -> Result<(), BuildError> {
        let set = self.bool_or(field, false)?;
        self.expect(field, !set);
        Ok(())
    }

    /// Reports the field unless it holds the value for which it does nothing.
    pub fn expect(&mut self, field: &str, does_nothing: bool) {
        if !does_nothing {
            self.reasons.push(Reason::Field { field: field.to_owned() });
        }
    }

    /// Reports a field of a newer game that the file has and that is not false, also when the class is not known to have it.
    pub fn expect_unset(&mut self, field: &str) {
        self.read.insert(field.to_owned());
        let set = self.object.stored().any(|(name, node)| name == field && node.ty != s2_kv3::WireType::False);
        self.expect(field, !set);
    }

    /// Reports a difference to the game that the fields bring with them.
    pub fn differs(&mut self, reason: Reason) {
        self.reasons.push(reason);
    }

    pub(crate) fn check_unread(&mut self) {
        let mut seen = BTreeSet::new();
        for (name, _) in self.object.stored() {
            // A key the class does not have is never read by the engine either.
            if seen.insert(name) && !self.read.contains(name) && differs(self.object, name) {
                self.reasons.push(Reason::Field { field: name.to_owned() });
            }
        }
    }
}

/// Whether a stored field reads as something else than its default.
fn differs(object: ObjectRef<'_>, name: &str) -> bool {
    let Ok(f) = object.field(name) else { return false };
    match f.field.ty {
        Type::Class(_) => object.object(name).is_ok_and(|o| o.stored().any(|(inner, _)| differs(o, inner))),
        Type::Vec(_) | Type::Pointer(_) => f.node.is_some_and(|n| !n.is_empty()),
        ty => {
            let default = default_node(f.owner, f.field).and_then(|(n, _)| Value::read(ty, s2_kv3::NodeRef { ty: n.ty, flag: n.flag, value: &n.value }).ok());
            object.get(name).ok().flatten() != default
        }
    }
}
