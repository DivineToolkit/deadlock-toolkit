//! The step loop: one frame of one system.

use std::num::NonZeroU32;
use std::ops::Range;
use std::sync::Arc;

use s2_particle::List;

use crate::attribute::{Attribute, AttributeSet};
use crate::draw::{DrawCx, DrawList};
use crate::error::{Limits, SimError};
use crate::math::Reciprocal;
use crate::op::{Role, State, StepCx};
use crate::point::{ControlPoint, ControlPoints};
use crate::program::{Function, Program};
use crate::random::Random;
use crate::store::Particles;
use crate::tables::Tables;
use crate::value::{Scope, Span};

/// Added to the salt after each function that ran.
const SALT: i32 = 17;

/// A system's clocks, in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Time {
    /// Simulated time.
    pub current: f32,
    /// Before the last step.
    pub previous: f32,
    /// The last step.
    pub dt: f32,
    /// The step before that.
    pub previous_dt: f32,
    /// The sum of the frames; behind `current` when a minimum step ran ahead.
    pub target: f32,
    /// Whether the system was stopped.
    pub in_endcap: bool,
    /// When it was, if the stop also started the endcap's clock; otherwise the start of an earlier endcap, or 0.
    pub endcap_start: f32,
}

impl Default for Time {
    fn default() -> Self {
        Time { current: 0.0, previous: f32::MAX, dt: 0.0, previous_dt: 0.05, target: 0.0, in_endcap: false, endcap_start: 0.0 }
    }
}

impl Time {
    /// Seconds in the endcap, 0 before it (`5D213`). After a stop that did not start the clock it is the system's age.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub seed: Seed,
    pub limits: Limits,
    pub reciprocal: Reciprocal,
}

impl Default for Options {
    fn default() -> Self {
        Options { seed: Seed::Unseeded(1), limits: Limits::default(), reciprocal: Reciprocal::default() }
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

/// One running particle system. A clone runs on exactly as the original does.
#[derive(Debug, Clone)]
pub struct Sim {
    program: Arc<Program>,
    cx: StepCx,
    states: Vec<State>,
    /// Whether initializers take one particle at a time.
    single: bool,
    first_frame: bool,
    frozen: bool,
    ahead: bool,
    frames: i32,
}

impl Sim {
    pub fn new(program: Arc<Program>, tables: Arc<Tables>, options: Options) -> Result<Sim, SimError> {
        let (wanted, limit) = (program.definition.max_particles, options.limits.max_particles);
        if wanted > limit {
            return Err(SimError::TooManyParticles { wanted, limit });
        }
        let (seed, single) = match options.seed {
            Seed::Unseeded(number) => (number, false),
            Seed::Explicit(seed) => (seed.get(), true),
        };
        let mut random = Random::new(tables, seed);
        let states = new_states(&program, &mut random);
        let particles = Particles::new(wanted, program.masks, |a| program.definition.default(a));
        let cx = StepCx {
            particles,
            points: ControlPoints::default(),
            time: Time::default(),
            random,
            reciprocal: options.reciprocal,
            span: Span::default(),
            batch_number: 0,
            emitted: Emitted::default(),
            pending: AttributeSet::EMPTY,
            killed: Vec::new(),
            forces: None,
        };
        Ok(Sim { program, cx, states, single, first_frame: true, frozen: false, ahead: false, frames: 0 })
    }

    pub fn program(&self) -> &Arc<Program> {
        &self.program
    }

    /// Whether the program runs everything by the game's rules, with the game's own tables. The numbers of one match can
    /// still differ: without an explicit seed they hang on what that machine played before, and [`Reciprocal::Exact`] is
    /// closer to `1/x` than the game.
    pub fn is_exact(&self) -> bool {
        self.program.report().is_exact() && self.cx.random.tables().are_the_games()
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

    /// Moves a control point from the next frame on; false past the last one.
    pub fn set_point(&mut self, index: usize, point: ControlPoint) -> bool {
        self.cx.points.set(index, point, self.cx.time.current)
    }

    /// Whether nothing is alive and nothing will be emitted any more.
    pub fn finished(&self) -> bool {
        !self.first_frame
            && self.cx.particles.is_empty()
            && self.cx.time.current > 0.0
            && self.program.list(List::Emitters).all(|(i, f)| match (f.built.as_ref().map(|b| &b.role), self.states.get(i)) {
                (Some(Role::Emitter(e)), Some(s)) => e.finished_with(s, &self.cx.time, f.gate.has_faded(self.cx.now())),
                _ => true,
            })
    }

    /// Starts over at time 0 without particles. The random counters run on, as in the engine, so the result differs.
    pub fn restart(&mut self) {
        self.cx.particles.clear();
        self.cx.time = Time::default();
        self.cx.emitted = Emitted::default();
        self.cx.random.draw_slots(0);
        let program = Arc::clone(&self.program);
        // `3FCF0`
        for (f, state) in program.functions.iter().zip(&mut self.states) {
            self.cx.random.draw_slots_to(f.slots);
            if let Some(built) = &f.built {
                built.restart(state, &mut self.cx);
            }
        }
        (self.first_frame, self.frozen, self.ahead) = (true, false, false);
    }

    /// Simulates one frame of `dt` seconds (`474F0`) and returns the number of steps it took. The result depends on the
    /// frame length, as it does in the game. A `dt` that is not a positive number only starts the effect.
    pub fn step(&mut self, dt: f32) -> u32 {
        if self.frozen {
            return 0;
        }
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        if self.first_frame {
            self.start();
        }
        if dt < 1e-22 {
            return 0;
        }
        let steps = self.run_frame(dt);
        self.cx.points.end_frame();
        self.frozen = self.cx.time.current > self.program.definition.stop_after;
        steps
    }

    fn run_frame(&mut self, mut dt: f32) -> u32 {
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
            steps += 1;
        }
        self.cx.emitted.before = self.cx.emitted.before.wrapping_add(self.cx.emitted.frame);
        steps
    }

    // `442C0`
    fn start(&mut self) {
        let program = Arc::clone(&self.program);
        self.first_frame = false;
        self.frames = 0;
        self.cx.points.end_frame();
        self.cx.random.salt = 0;
        for (i, f) in program.list(List::PreEmission) {
            if let Some(strength) = f.gate.strength(&mut self.cx) {
                self.operate(&program, i, strength);
                // What an operator places at the start did not move there (`443E1`).
                self.cx.points.end_frame();
            }
            self.cx.random.salt += SALT;
        }
        if program.definition.initial_particles > 0 {
            let new = self.cx.particles.create(program.definition.initial_particles);
            self.cx.span.number = 0;
            self.initialize(&program, new, AttributeSet::EMPTY, -1);
        }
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
        for (i, f) in program.list(List::PreEmission) {
            if let Some(strength) = f.gate.strength(&mut self.cx).filter(|_| !f.run_once) {
                self.operate(program, i, strength);
                self.cx.random.salt += SALT;
            }
        }
        self.cx.emitted.step = 0;
        for (i, f) in program.list(List::Emitters) {
            let Some(strength) = f.gate.strength(&mut self.cx) else { continue };
            let (Some(Role::Emitter(e)), Some(state)) = (f.built.as_ref().map(|b| &b.role), self.states.get_mut(i)) else { continue };
            let new = e.emit_with(state, &mut self.cx, strength);
            if !new.is_empty() {
                let count = new.len() as i32;
                self.cx.span.number = self.cx.emitted.before.wrapping_add(self.cx.emitted.step);
                self.initialize(program, new, f.writes, f.emitter);
                self.cx.emitted.step = self.cx.emitted.step.wrapping_add(count);
                self.cx.emitted.frame = self.cx.emitted.frame.wrapping_add(count);
            }
        }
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
    }

    fn operate(&mut self, program: &Program, i: usize, strength: f32) {
        let role = program.functions.get(i).and_then(|f| f.built.as_ref()).map(|b| &b.role);
        if let Some(Role::Operator(f)) = role {
            if f.forced() {
                let lent = program.list(List::Forces).filter_map(|(k, _)| Some((k, std::mem::replace(self.states.get_mut(k)?, State::empty()))));
                self.cx.forces = Some((Arc::clone(&self.program), lent.collect()));
            }
        }
        if let (Some(Role::Operator(f)), Some(state)) = (role, self.states.get_mut(i)) {
            f.run_with(state, &mut self.cx, strength);
        }
        for (k, state) in self.cx.forces.take().into_iter().flat_map(|(_, lent)| lent) {
            if let Some(slot) = self.states.get_mut(k) {
                *slot = state;
            }
        }
        if !self.cx.killed.is_empty() {
            let mut killed = std::mem::take(&mut self.cx.killed);
            killed.sort_unstable();
            killed.dedup();
            killed.retain(|k| *k < self.cx.particles.len());
            self.cx.particles.remove(&killed, program.keep_order);
        }
    }

    // `1A2C0`
    fn initialize(&mut self, program: &Program, new: Range<usize>, emitter_written: AttributeSet, emitter: i32) {
        let live = program.masks.live;
        self.cx.pending = !emitter_written & (live | program.masks.written);
        for (i, f) in program.list(List::Initializers) {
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
        self.fill(self.cx.pending, &new);
        self.cx.pending = AttributeSet::EMPTY;
        self.cx.span = Span::default();
        self.cx.particles.keep_initial(new);
    }

    fn fill(&mut self, set: AttributeSet, new: &Range<usize>) {
        self.cx.particles.fill_defaults(set, new.clone(), self.cx.time.current, &mut self.cx.random);
    }

    /// Replaces `out` with what the renderers show now, one batch per renderer that draws, in drawing order.
    pub fn draw(&self, out: &mut DrawList) {
        let mut spare = std::mem::take(&mut out.sprites);
        // Drawing must not move the simulation's own counters.
        let mut random = self.cx.random.clone();
        for (_, f) in self.program.list(List::Renderers) {
            let Some(Role::Renderer(r)) = f.built.as_ref().map(|b| &b.role) else { continue };
            let mut cx = DrawCx::new(&self.cx, &mut random);
            if f.gate.strength(&mut cx).is_none() {
                continue;
            }
            let mut batch = spare.pop().unwrap_or_default();
            batch.reset(f.index);
            r.draw(&mut cx, &mut batch);
            out.sprites.push(batch);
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
