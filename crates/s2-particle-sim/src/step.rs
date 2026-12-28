//! The step loop: one frame of a system and of those below it.

mod stop;

use std::num::NonZeroU32;
use std::ops::Range;
use std::sync::Arc;

use s2_particle::List;
pub use stop::Stop;

use crate::attribute::{Attribute, AttributeSet};
use crate::bounds;
use crate::draw::{DrawCx, DrawList, RendererSettings};
use crate::error::{Limits, SimError};
use crate::gate::Gate;
use crate::math::Reciprocal;
use crate::model::{DrawnModels, Held, ModelShape, Models, Pose};
use crate::op::{AnyRenderer, Role, State, StepCx};
use crate::point::{ControlPoint, ControlPoints};
use crate::program::{Function, Program};
use crate::random::Random;
use crate::report::Reason;
use crate::snapshot::Snapshots;
use crate::store::Particles;
use crate::tables::Tables;
use crate::tree::{Child, Events, Place};
use crate::value::Span;
use crate::world::FlatGround;

/// Added to the salt after each function that ran.
const SALT: i32 = 17;

/// Frames simulated before the first one shows; the game has no limit, and no file asks for more than 150.
const MOST_FRAMES_AGAIN: u32 = 4096;

/// A system's clocks, in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Time {
    /// Simulated time. Below 0 a child still waits: for its delay, or without end when it is asleep.
    pub current: f32,
    /// Before the last step; before the first one far ahead.
    pub previous: f32,
    /// The last step.
    pub dt: f32,
    /// The step before that; after a frame, the length of the whole frame.
    pub previous_dt: f32,
    /// The sum of the frames; behind `current` when a minimum step ran ahead.
    pub target: f32,
    /// Whether the system was stopped.
    pub in_endcap: bool,
    /// When it was, if the stop also started the endcap's clock; otherwise the start of an earlier endcap. Before the first
    /// one it is `f32::MIN`, and 0 after a restart; a system only for the endcap keeps that while it runs.
    pub endcap_start: f32,
    /// Where the clock of the functions' fades starts: when an operator of the parent made them begin anew, or 0.
    pub restarted: f32,
}

impl Default for Time {
    /// Of a new system (`378D5`).
    fn default() -> Self {
        Time { current: 0.0, previous: 1e23, dt: 0.0, previous_dt: 0.05, target: 0.0, in_endcap: false, endcap_start: f32::MIN, restarted: 0.0 }
    }
}

impl Time {
    /// Seconds in the endcap, 0 before it (`5D213`). Past every limit after a stop that did not start the clock, and in a
    /// child only for the endcap, unless the effect was restarted before: then it is the system's age.
    pub fn endcap_age(&self) -> f32 {
        if self.in_endcap {
            self.current - self.endcap_start
        } else {
            0.0
        }
    }
}

/// Particles emitted, which number new ones (`474F0`, `1A2C0`).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Emitted {
    /// In the frames before.
    pub(crate) before: i32,
    frame: i32,
    step: i32,
}

/// What the random numbers start from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Seed {
    /// As the game plays effects: seeded from the memory address and the clock, for which this number stands, so equal
    /// numbers give equal runs. Initializers take larger batches in groups of four.
    Unseeded(u32),
    /// As the engine runs a system created with a seed: initializers take one particle at a time.
    Explicit(NonZeroU32),
}

/// How a simulation starts and computes. Later versions add fields: write `Options { light, ..Options::default() }`, or start
/// from [`seeded`](Options::seeded) or [`unseeded`](Options::unseeded), and never name every field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub seed: Seed,
    pub limits: Limits,
    pub reciprocal: Reciprocal,
    /// The light of the scene everywhere in it, for the classes that take it on; white as where the game knows none.
    pub light: [u8; 3],
    /// The clock of the machine when the effect is made, in milliseconds; it goes on with the frames. The game moves the noise
    /// of two classes by it (`m_flWorldTimeScale`), so there an effect never plays twice alike.
    pub world_time: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options { seed: Seed::Unseeded(1), limits: Limits::default(), reciprocal: Reciprocal::default(), light: [255; 3], world_time: 0 }
    }
}

impl Options {
    /// The defaults with this number in place of the address and the clock.
    pub fn unseeded(number: u32) -> Options {
        Options { seed: Seed::Unseeded(number), ..Options::default() }
    }

    /// The defaults with this explicit seed; 0 counts as 1.
    pub fn seeded(seed: u32) -> Options {
        Options { seed: Seed::Explicit(NonZeroU32::new(seed).unwrap_or(NonZeroU32::MIN)), ..Options::default() }
    }
}

/// One system of a running effect, to give it points and models apart from those of the system above; see
/// [`Sim::nested`]. What it is given goes to all below it too, and stays until the same point is given again, here or to
/// a system above: that reaches this one as well.
#[derive(Debug)]
pub struct Nested<'a>(&'a mut Sim);

impl Nested<'_> {
    /// See [`Sim::set_point`].
    pub fn set_point(&mut self, index: usize, point: ControlPoint) -> bool {
        self.0.set_point(index, point)
    }

    /// See [`Sim::place_point`].
    pub fn place_point(&mut self, index: usize, position: [f32; 3]) -> bool {
        self.0.place_point(index, position)
    }

    /// See [`Sim::set_model`].
    pub fn set_model(&mut self, point: usize, model: Option<Arc<ModelShape>>) -> bool {
        self.0.set_model(point, model)
    }

    /// See [`Sim::set_pose`].
    pub fn set_pose(&mut self, point: usize, pose: Arc<Pose>) -> bool {
        self.0.set_pose(point, pose)
    }
}

/// One running particle system, with its children when it comes from [`Effect::play`](crate::Effect::play). A clone runs on
/// exactly as the original does.
#[derive(Debug, Clone)]
pub struct Sim {
    program: Arc<Program>,
    pub(crate) cx: StepCx,
    pub(crate) states: Vec<State>,
    /// Whether initializers take one particle at a time.
    single: bool,
    first_frame: bool,
    frozen: bool,
    ahead: bool,
    frames: i32,
    /// Asked for since the last frame.
    stops: Vec<Stop>,
    place: Place,
    /// Put to sleep by an operator of the parent.
    asleep: bool,
    /// Starts running inside each other.
    starting: u8,
    /// Whether the points' last places were set since the system was new or restarted (the system's +8C4, bit 1).
    settled: bool,
    /// The most particles it had right after some were born.
    most: usize,
}

impl StepCx {
    fn tell(&mut self, event: Events, particles: &[usize]) {
        if self.answers(event) && !particles.is_empty() {
            self.each_child(|c| c.answer(event, particles));
        }
    }

    /// Tells the children at once of what was [raised](StepCx::raise) of these events, one event after the other in this order.
    pub fn tell_raised(&mut self, order: &[Events]) {
        for event in order {
            let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.raised).into_iter().partition(|(e, _)| e == event);
            self.raised = later;
            now.iter().for_each(|(_, particles)| self.tell(*event, particles));
        }
    }
}

impl Sim {
    /// One system without its children.
    pub fn new(program: Arc<Program>, tables: Arc<Tables>, options: Options) -> Result<Sim, SimError> {
        Sim::with_children(program, tables, options, Place::default(), Vec::new())
    }

    pub(crate) fn with_children(program: Arc<Program>, tables: Arc<Tables>, options: Options, place: Place, children: Vec<Child>) -> Result<Sim, SimError> {
        let (wanted, limit) = (program.definition.max_particles, options.limits.max_particles);
        if wanted > limit {
            return Err(SimError::TooManyParticles { wanted, limit });
        }
        let (seed, single) = match options.seed {
            Seed::Unseeded(number) => (number, false),
            Seed::Explicit(seed) => (seed.get(), true),
        };
        let mut random = Random::new(tables, seed);
        let mut states = new_states(&program, &mut random);
        let mut masks = program.masks;
        let mut values = program.values;
        let (mut answered, below) = (Events::NONE, children.iter().filter_map(Child::sim).map(Sim::program));
        for child in below {
            answered = answered | child.events;
            values |= child.values;
            if child.parent_ids {
                masks.live |= Attribute::ID.set();
            }
        }
        let particles = Particles::new(wanted, masks, |a| program.definition.default(a));
        let mut cx = StepCx {
            particles,
            points: ControlPoints::default().with_values(values),
            time: Time::default(),
            random,
            reciprocal: options.reciprocal,
            light: options.light,
            clock: options.world_time.into(),
            span: Span::default(),
            batch_number: 0,
            emitted: Emitted::default(),
            pending: AttributeSet::EMPTY,
            killed: Vec::new(),
            raised: Vec::new(),
            lent: None,
            stopped: false,
            stop: None,
            restarts: false,
            freezes: false,
            emitters_done: false,
            parent: None,
            children,
            event: Vec::new(),
            per_event: 1.0,
            endcap_only: place.endcap_only,
            from: None,
            asks_gate: false,
            unseen_before_sleep: program.definition.unseen_before_sleep,
            world: Arc::new(FlatGround::default()),
            untimed: false,
            planes: Default::default(),
            answered,
            models: Models::default(),
            held: Held::default(),
            bounds: bounds::NOTHING,
            snapshots: Snapshots::default(),
        };
        for (f, state) in program.functions.iter().zip(&mut states) {
            if let Some(built) = &f.built {
                built.begin(state, &mut cx);
            }
        }
        Ok(Sim {
            program,
            cx,
            states,
            single,
            first_frame: true,
            frozen: false,
            ahead: false,
            frames: 0,
            stops: Vec::new(),
            place,
            asleep: false,
            starting: 0,
            settled: false,
            most: 0,
        })
    }

    pub fn program(&self) -> &Arc<Program> {
        &self.program
    }

    /// This system and all below it, in the order of [`Effect::systems`](crate::Effect::systems). Draw each on its own, so
    /// that one can be left out.
    pub fn systems(&self) -> Vec<&Sim> {
        let mut all = vec![self];
        self.cx.children().for_each(|c| all.extend(c.systems()));
        all
    }

    /// The systems right below, in the file's order.
    pub fn children(&self) -> impl Iterator<Item = &Sim> {
        self.cx.children()
    }

    /// A system of this effect by its [number](Sim::system), this one or one below it, to give it points and models of its
    /// own; `None` when there is none.
    pub fn nested(&mut self, system: usize) -> Option<Nested<'_>> {
        if self.place.system == system {
            return Some(Nested(self));
        }
        self.cx.children_mut().find_map(|c| c.nested(system))
    }

    /// Which of [`Effect::systems`](crate::Effect::systems) it is.
    pub fn system(&self) -> usize {
        self.place.system
    }

    /// `m_nGroupID`, by which operators of the parent pick their children.
    pub fn group(&self) -> i32 {
        self.program.definition.group
    }

    /// Whether it starts only when its parent is stopped with an endcap.
    pub fn is_endcap_only(&self) -> bool {
        self.place.endcap_only
    }

    /// Whether the program runs everything by the game's rules, with the game's own tables. The numbers of one match can
    /// still differ: without an explicit seed they hang on what that machine played before, and [`Reciprocal::Exact`] is
    /// closer to `1/x` than the game. The last digits of some classes can too:
    /// [`SystemReport::rounding`](crate::SystemReport::rounding).
    pub fn is_exact(&self) -> bool {
        self.program.report().is_exact() && self.cx.random.tables().are_the_games() && self.remarks().is_empty()
    }

    /// Where this system has left the game since it was made or [restarted](Sim::restart), beyond what the report of its
    /// program tells. Those below tell their own.
    pub fn remarks(&self) -> Vec<Reason> {
        let unmeasured = self.program.asks_bounds && self.systems().iter().any(|s| s.draws_unmeasured());
        [
            (self.cx.models.unnumbered && self.program.follows_hitboxes(), Reason::Unnumbered),
            (unmeasured, Reason::ModelBox),
            (self.cx.held.unanswered, Reason::DrawnModel),
            (self.cx.untimed, Reason::SheetTimes),
            (self.lacks_a_style(), Reason::LightStyle),
        ]
        .into_iter()
        .filter_map(|(is, reason)| is.then_some(reason))
        .collect()
    }

    /// Whether it draws models nobody gave a box for. That of a control point has no name to give one by.
    fn draws_unmeasured(&self) -> bool {
        self.program.renderers().any(|(_, r)| match r {
            RendererSettings::Model(m) => self.cx.models.has(m.point) || m.models.iter().flatten().any(|name| self.cx.models.size(name).is_none()),
            _ => false,
        })
    }

    fn lacks_a_style(&self) -> bool {
        self.program.renderers().any(|(_, r)| matches!(r, RendererSettings::Omni(o) if o.style.as_ref().is_some_and(|s| self.cx.models.style(s).is_none())))
    }

    pub fn particles(&self) -> &Particles {
        &self.cx.particles
    }

    pub fn time(&self) -> Time {
        self.cx.time
    }

    pub fn points(&self) -> &ControlPoints {
        &self.cx.points
    }

    pub fn random(&self) -> &Random {
        &self.cx.random
    }

    /// Moves a control point from the next frame on, of the systems below too; false past the last one.
    pub fn set_point(&mut self, index: usize, point: ControlPoint) -> bool {
        self.cx.set_point(index, point)
    }

    /// The same without turning it, as the game moves a point that it only gives a position: the axes that functions gave
    /// it stay.
    pub fn place_point(&mut self, index: usize, position: [f32; 3]) -> bool {
        self.cx.place_point(index, position)
    }

    /// Simulates one frame of `dt` seconds (`474F0`) and returns the number of steps it took. The result depends on the
    /// frame length, as it does in the game. A `dt` that is not a positive number only starts the effect.
    pub fn step(&mut self, dt: f32) -> u32 {
        self.step_with(dt, &mut |_| None)
    }

    /// The same for an effect whose control points go with the models it draws: asks `models` where such a model stands
    /// each time one was moved, before the systems below take their steps, which see it in the same frame as in the game.
    /// Of points it does not answer for, [`remarks`](Sim::remarks) tells.
    pub fn step_with(&mut self, dt: f32, models: &mut DrawnModels<'_>) -> u32 {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.change();
        self.tick(f64::from(dt) * 1000.0);
        let steps = self.advance(dt, models);
        self.remember();
        steps
    }

    /// The machine's clock stands still in frames simulated anew.
    fn tick(&mut self, milliseconds: f64) {
        self.cx.clock += milliseconds;
        self.cx.each_child(|c| c.tick(milliseconds));
    }

    /// Lets the renderers keep what they do when a frame is drawn, which those simulated anew never are.
    fn remember(&mut self) {
        self.each_renderer(|r, state, cx, shown| {
            if shown {
                r.remember_with(state, cx);
            }
        });
        self.cx.each_child(Sim::remember);
    }

    /// Lets them change the particles, once the page has drawn the frame.
    fn change(&mut self) {
        let program = Arc::clone(&self.program);
        for (i, def) in program.list(List::Renderers) {
            if let (Some(Role::Renderer(r)), Some(state)) = (def.built.as_ref().map(|b| &b.role), self.states.get_mut(i)) {
                r.change_with(state, &mut self.cx.particles);
            }
        }
        self.cx.each_child(Sim::change);
    }

    pub(crate) fn freeze(&mut self) {
        self.frozen = true;
        self.cx.each_child(Sim::freeze);
    }

    fn advance(&mut self, dt: f32, models: &mut DrawnModels<'_>) -> u32 {
        for stop in std::mem::take(&mut self.stops) {
            self.stop_now(stop);
        }
        if self.frozen {
            return 0;
        }
        if self.cx.time.current < 0.0 {
            // The frame that crosses 0 is not simulated.
            if dt >= 1e-22 {
                self.cx.time.current += dt;
                self.settle(dt);
            }
            return 0;
        }
        if self.first_frame && self.program.definition.pre_simulated != 0.0 {
            return self.pre_simulate(self.program.definition.pre_simulated, models);
        }
        if self.first_frame {
            self.start();
        }
        if dt < 1e-22 {
            return 0;
        }
        let steps = self.run_frame(dt, models);
        self.cx.each_child(|c| _ = c.advance(dt, models));
        self.settle(dt);
        if self.program.asks_bounds {
            self.cx.bounds = self.measure().unwrap_or(bounds::NOTHING);
        }
        self.frozen = self.cx.time.current > self.program.definition.stop_after;
        self.frozen |= std::mem::take(&mut self.cx.freezes);
        steps
    }

    /// Puts the system and those below it at `to`, as if it had played all along (`1AB20`): a first frame that is not
    /// simulated otherwise. Each emitter has the last seconds simulated anew for itself.
    fn pre_simulate(&mut self, to: f32, models: &mut DrawnModels<'_>) -> u32 {
        if self.asleep && self.cx.time.current == f32::MIN || to <= self.cx.time.current {
            return 0;
        }
        if self.first_frame {
            self.start();
        }
        self.settle(to - self.cx.time.current);
        (self.cx.time.current, self.cx.time.target) = (to, to);
        let program = Arc::clone(&self.program);
        let mut steps = 0;
        for (i, f) in program.list(List::Emitters) {
            if let (Some(Role::Emitter(e)), Some(state)) = (f.built.as_ref().map(|b| &b.role), self.states.get_mut(i)) {
                e.skipped_with(state, &mut self.cx, to);
            }
            steps += self.simulate_again(&f.gate, models);
        }
        let in_endcap = self.cx.time.in_endcap;
        self.cx.each_child(|c| {
            if in_endcap || !c.place.endcap_only {
                steps += c.pre_simulate(to - c.place.delay, models);
            }
        });
        steps
    }

    /// From the time an emitter asked for up to now, in whole frames. Each sets its salt to 0 by itself.
    fn simulate_again(&mut self, gate: &Gate, models: &mut DrawnModels<'_>) -> u32 {
        if std::mem::take(&mut self.cx.asks_gate) {
            gate.strength(&mut self.cx);
        }
        let Some(mut at) = self.cx.from.take() else { return 0 };
        let (to, frame) = (self.cx.time.current, self.program.definition.max_step);
        self.cx.time.target = at;
        let (mut steps, mut frames) = (0, 0);
        while to > at && frames < MOST_FRAMES_AGAIN {
            self.cx.time.current = at;
            steps += self.advance(frame, models);
            at += frame;
            frames += 1;
        }
        steps
    }

    fn run_frame(&mut self, mut dt: f32, models: &mut DrawnModels<'_>) -> u32 {
        let program = Arc::clone(&self.program);
        let d = &program.definition;
        if d.max_sim_time != 0.0 && self.frames <= d.min_frames {
            if self.cx.time.current + dt > d.max_sim_time {
                dt = d.min_sim_time.max(d.max_sim_time - self.cx.time.current);
            }
            self.frames = self.frames.saturating_add(1);
        }
        let mut remaining = dt.min(d.max_step * 10.0);
        let time = &mut self.cx.time;
        time.target += remaining;
        if time.target >= time.previous && time.current > time.target {
            // An earlier step already ran past this frame.
            remaining = 0.0;
        } else {
            self.ahead = false;
        }
        self.cx.emitted.frame = 0;
        self.cx.per_event = 1.0;
        let mut steps = 0;
        // Ten full steps use a frame up; rounding can leave one more, tiny.
        while remaining > 0.0 && steps < 12 {
            let mut step = remaining;
            if remaining > d.max_step {
                step = d.max_step;
            } else if d.min_step > remaining {
                step = d.min_step;
                self.ahead = true;
            }
            remaining -= step;
            self.run_step(&program, step);
            self.hold(&program, models);
            steps += 1;
        }
        self.cx.emitted.before = self.cx.emitted.before.wrapping_add(self.cx.emitted.frame);
        steps
    }

    // `43DA0`
    fn settle(&mut self, dt: f32) {
        self.cx.points.end_frame();
        self.cx.time.previous_dt = dt;
        self.settled = true;
    }

    // `442C0`
    fn start(&mut self) {
        // An operator that stops its system meanwhile makes the engine do all of this once more inside (`4C63B`).
        if self.starting > 1 {
            return;
        }
        self.starting += 1;
        let program = Arc::clone(&self.program);
        self.frames = 0;
        (self.cx.time.previous, self.cx.time.dt) = (Time::default().previous, 0.0);
        // A child that waited has the length and the places of its last frame.
        if !self.settled {
            self.settle(Time::default().previous_dt);
        }
        self.cx.random.salt = 0;
        self.cx.emitters_done = self.emitters_finished();
        for (i, f) in program.list(List::PreEmission) {
            if let Some(strength) = f.gate.strength(&mut self.cx) {
                self.operate(&program, i, strength);
                // What an operator places at the start did not move there (`443E1`).
                self.settle(Time::default().previous_dt);
            }
            self.cx.random.salt += SALT;
        }
        if program.definition.initial_particles > 0 {
            self.cx.particles.remove_all();
            let new = self.cx.particles.create(program.definition.initial_particles);
            self.cx.span.number = 0;
            self.initialize(&program, new, AttributeSet::EMPTY, -1, false);
        }
        self.first_frame = false;
        self.starting -= 1;
    }

    fn run_step(&mut self, program: &Program, dt: f32) {
        let time = &mut self.cx.time;
        if time.dt != 0.0 {
            time.previous_dt = time.dt;
        }
        time.previous = time.current;
        time.current += dt;
        time.dt = dt;
        if self.ahead {
            self.cx.particles.save_ahead();
        } else {
            self.cx.particles.drop_ahead();
        }

        self.cx.random.salt = 0;
        self.cx.emitters_done = self.emitters_finished();
        for (i, f) in program.list(List::PreEmission) {
            if let Some(strength) = f.gate.strength(&mut self.cx).filter(|_| !f.run_once) {
                self.operate(program, i, strength);
                self.cx.random.salt += SALT;
            }
        }
        self.emit(program, Events::NONE);
        self.cx.random.salt = 0;
        for (i, f) in program.list(List::Operators) {
            if self.cx.particles.is_empty() {
                break;
            }
            if let Some(strength) = f.gate.strength(&mut self.cx) {
                self.operate(program, i, strength);
                if self.cx.particles.is_empty() {
                    break;
                }
                self.cx.random.salt += SALT;
            }
        }
        self.follow(program);
    }

    /// What the renderers do in every step. Their inputs draw from the system's own random numbers.
    fn follow(&mut self, program: &Program) {
        let mut random = self.cx.random.clone();
        for (i, f) in program.list(List::Renderers).filter(|(_, f)| !f.gate.is_disabled()) {
            let mut cx = DrawCx::new(&self.cx, &mut random);
            let shown = f.gate.strength(&mut cx).is_some();
            cx.gate = Some(&f.gate);
            if let (Some(Role::Renderer(r)), Some(state)) = (f.built.as_ref().map(|b| &b.role), self.states.get_mut(i)) {
                r.follow_with(state, &mut cx, shown, self.most);
                r.mark_with(state, &mut self.cx.particles);
            }
        }
        self.cx.random = random;
    }

    /// Emits for the step, or for an event of the parent's particles (`44500`).
    fn emit(&mut self, program: &Program, event: Events) {
        self.cx.emitted.step = 0;
        for (i, f) in program.list(List::Emitters) {
            let answers = f.events();
            if answers != event && !answers.has_any(event) {
                continue;
            }
            let Some(strength) = f.gate.strength(&mut self.cx) else { continue };
            let (Some(Role::Emitter(e)), Some(state)) = (f.built.as_ref().map(|b| &b.role), self.states.get_mut(i)) else { continue };
            let new = e.emit_with(state, &mut self.cx, strength);
            if !new.is_empty() {
                let count = new.len() as i32;
                self.cx.span.number = self.cx.emitted.before.wrapping_add(self.cx.emitted.step);
                self.initialize(program, new.clone(), f.writes, f.emitter, !event.is_empty());
                self.cx.emitted.step = self.cx.emitted.step.wrapping_add(count);
                self.cx.emitted.frame = self.cx.emitted.frame.wrapping_add(count);
                if self.cx.answers(Events::SPAWNED | Events::CULLED_ON_SPAWN) {
                    let (alive, culled): (Vec<_>, Vec<_>) = new.partition(|i| self.cx.particles.float(Attribute::LIFETIME, *i) > 0.0);
                    self.tell(Events::CULLED_ON_SPAWN, &culled);
                    self.tell(Events::SPAWNED, &alive);
                }
            }
        }
    }

    /// Makes the children that answer an event of these particles emit.
    fn tell(&mut self, event: Events, particles: &[usize]) {
        self.cx.tell(event, particles);
    }

    /// Tells of an event and removes what it kills (`36FE0`).
    fn happen(&mut self, program: &Program, event: Events, mut particles: Vec<usize>) {
        particles.retain(|i| *i < self.cx.particles.len());
        self.tell(event, &particles);
        if event == Events::KILLED && !particles.is_empty() {
            self.cx.particles.remove(&particles, program.keep_order);
            self.cx.tell_places();
        }
    }

    // Neither the time nor the first frame is asked for.
    fn answer(&mut self, event: Events, particles: &[usize]) {
        self.cx.event = particles.to_vec();
        let program = Arc::clone(&self.program);
        self.emit(&program, event);
        self.cx.event = Vec::new();
    }

    fn operate(&mut self, program: &Program, i: usize, strength: f32) {
        let role = program.functions.get(i).and_then(|f| f.built.as_ref()).map(|b| &b.role);
        if let Some(Role::Operator(f)) = role {
            if f.forced() {
                let taken = program.list(List::Forces).chain(program.list(List::Constraints));
                let lent = taken.filter_map(|(k, _)| Some((k, std::mem::replace(self.states.get_mut(k)?, State::empty()))));
                self.cx.lent = Some((Arc::clone(&self.program), lent.collect()));
            }
        }
        if let (Some(Role::Operator(f)), Some(state)) = (role, self.states.get_mut(i)) {
            f.run_with(state, &mut self.cx, strength);
        }
        for (k, state) in self.cx.lent.take().into_iter().flat_map(|(_, lent)| lent) {
            if let Some(slot) = self.states.get_mut(k) {
                *slot = state;
            }
        }
        if std::mem::take(&mut self.cx.restarts) {
            self.restart_functions();
            if let (Some(Role::Operator(f)), Some(state)) = (role, self.states.get_mut(i)) {
                f.restarted_with(state, &mut self.cx);
            }
        }
        for (event, particles) in std::mem::take(&mut self.cx.raised) {
            self.happen(program, event, particles);
        }
        let mut killed = std::mem::take(&mut self.cx.killed);
        killed.sort_unstable();
        killed.dedup();
        self.happen(program, Events::KILLED, killed);
        if let Some(stop) = self.cx.stop.take() {
            self.stop_now(stop);
        }
    }

    // `1A2C0`
    fn initialize(&mut self, program: &Program, new: Range<usize>, emitter_written: AttributeSet, emitter: i32, for_event: bool) {
        let live = self.cx.particles.live();
        self.cx.pending = !emitter_written & (live | program.masks.written);
        for (i, f) in program.list(List::Initializers) {
            let waits = matches!(f.built.as_ref().map(|b| &b.role), Some(Role::Initializer(i)) if i.waits_for_events());
            if waits && !for_event {
                continue;
            }
            let gated = f.gate.strength(&mut self.cx).is_none();
            if gated || (f.emitter != -1 && f.emitter != emitter) || program.is_overridden(f, self.cx.pending) {
                continue;
            }
            // An attribute that is only read stays pending: an initializer that reads ids gets new ones.
            self.fill(self.cx.pending & live & (f.reads | f.writes), &new);
            if let (Some(Role::Initializer(f)), Some(state)) = (f.built.as_ref().map(|b| &b.role), self.states.get_mut(i)) {
                f.run_with(state, &mut self.cx, new.clone(), self.single);
            }
            self.cx.pending = self.cx.pending & !f.writes;
        }
        // What an operator stores from creation on is set, also where a renderer writes it.
        let stored = [List::PreEmission, List::Operators].into_iter().flat_map(|l| program.list(l)).fold(AttributeSet::EMPTY, |set, (_, f)| set | f.live);
        self.fill(self.cx.pending & live & stored, &new);
        self.cx.pending = self.cx.pending & !stored;
        // What only a renderer writes starts with what is left there.
        for (_, f) in program.list(List::Renderers) {
            self.cx.pending = self.cx.pending & !f.writes;
        }
        self.fill(self.cx.pending, &new);
        self.cx.pending = AttributeSet::EMPTY;
        self.cx.span = Span::default();
        for (_, f) in program.list(List::Renderers).filter(|(_, f)| !f.gate.is_disabled()) {
            if let Some(Role::Renderer(r)) = f.built.as_ref().map(|b| &b.role) {
                r.created_with(&mut self.cx, new.clone());
            }
        }
        self.cx.particles.keep_initial(new);
        self.most = self.most.max(self.cx.particles.len());
    }

    fn fill(&mut self, set: AttributeSet, new: &Range<usize>) {
        self.cx.particles.fill_defaults(set, new.clone(), self.cx.time.current, &mut self.cx.random);
    }

    /// Replaces `out` with what the renderers of this system show now, without those below it: one batch per renderer that
    /// draws, in drawing order.
    pub fn draw(&self, out: &mut DrawList) {
        let mut spare = std::mem::take(out);
        // Drawing must not move the simulation's own counters.
        let mut random = self.cx.random.clone();
        for (i, f) in self.program.list(List::Renderers) {
            let mut cx = DrawCx::new(&self.cx, &mut random);
            if f.gate.strength(&mut cx).is_none() {
                continue;
            }
            if let (Some(Role::Renderer(r)), Some(state)) = (f.built.as_ref().map(|b| &b.role), self.states.get(i)) {
                r.draw_with(state, &mut cx, f.index, &mut spare, out);
            }
        }
    }

    pub(crate) fn renderers(&self) -> impl Iterator<Item = (&dyn AnyRenderer, &State)> {
        self.program.list(List::Renderers).filter_map(|(i, f)| match f.built.as_ref().map(|b| &b.role) {
            Some(Role::Renderer(r)) => Some((&**r, self.states.get(i)?)),
            _ => None,
        })
    }

    /// Runs `f` for the renderers that keep something, with whether each is switched on.
    fn each_renderer(&mut self, mut f: impl FnMut(&dyn AnyRenderer, &mut State, &mut DrawCx<'_>, bool)) {
        let program = Arc::clone(&self.program);
        let mut random: Option<Random> = None;
        for (i, def) in program.list(List::Renderers) {
            if let (Some(Role::Renderer(r)), Some(state)) = (def.built.as_ref().map(|b| &b.role), self.states.get_mut(i)) {
                if !r.remembers() {
                    continue;
                }
                let mut cx = DrawCx::new(&self.cx, random.get_or_insert_with(|| self.cx.random.clone()));
                let shown = def.gate.strength(&mut cx).is_some();
                f(&**r, state, &mut cx, shown);
            }
        }
    }

    /// Particles alive.
    pub fn count(&self) -> usize {
        self.cx.particles.len()
    }

    /// One attribute of every particle, in storage order.
    pub fn floats(&self, a: Attribute) -> Vec<f32> {
        (0..self.count()).map(|i| self.cx.particles.float(a, i)).collect()
    }
}

// `38B80`
fn new_states(program: &Program, random: &mut Random) -> Vec<State> {
    let state = |f: &Function| {
        random.draw_slots_to(f.slots);
        f.built.as_ref().map_or_else(State::empty, |b| b.new_state(random))
    };
    program.functions.iter().map(state).collect()
}
