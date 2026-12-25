//! Stopping a system and what follows: its endcap, a restart, the end.

use std::sync::Arc;

use s2_particle::List;

use super::{Emitted, Sim, Time};
use crate::op::Role;
use crate::value::Scope;

/// How a system is stopped: the engine's four arguments, in its order (`4C590`).
///
/// | | `infinite_only` | `remove_all` | `wake_on_stop` | `play_endcap` |
/// |---|---|---|---|---|
/// | Let what lives go on and play the endcap | false | false | either | true |
/// | Clear it, but play the endcap | false | true | true | true |
/// | End it at once, but see `remove_all` | false | true | either | false |
/// | Let what lives go on without an endcap | false | false | false | false |
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stop {
    /// Stops only the emitters that would never end by themselves; one that emits a last time stops all the same.
    pub infinite_only: bool,
    /// Removes the particles at once. An emitter with `m_bForceEmitOnLastUpdate`, or a burst stopped before its first
    /// frame, still emits in the next step, as in the game; when nothing kills that particle the system is never
    /// [finished](Sim::is_finished). Drop the [`Sim`] to end it for certain.
    pub remove_all: bool,
    /// Keeps the system from falling asleep for 10 s. Nothing falls asleep here, so it changes nothing.
    pub wake_on_stop: bool,
    /// Starts the clock of the endcap. Without it the system is in the endcap all the same, but as if since ever.
    pub play_endcap: bool,
}

impl Sim {
    /// Stops the system before its next frame, as the game does for the effects it owns, so the endcap is `dt` old
    /// after the first step. A system that never ran starts first, unless its particles are to go.
    ///
    /// The endcap has no length: emitters emit no more, functions that run only in the endcap begin, the others end,
    /// and the system [is finished](Sim::is_finished) once nothing lives. Stopping again starts the endcap's clock anew.
    pub fn stop(&mut self, stop: Stop) {
        self.stops.push(stop);
    }

    /// Stops the system as abilities seem to: what lives goes on and the endcap plays. Inferred from the calls in the
    /// game's code; no ability's own call was read.
    pub fn stop_as_abilities_do(&mut self) {
        self.stop(Stop { wake_on_stop: true, play_endcap: true, ..Stop::default() });
    }

    /// Stops the system and all below it at once (`4C590`) and returns what the engine passes on to children: a caller
    /// that plays them as systems of their own does this itself, right after the call. A system from
    /// [`Effect::play`](crate::Effect::play) has seen to it.
    ///
    /// - a child that is not only for the endcap gets `stop_now` with what was returned, and so do the children below
    ///   it. Each counts from its own time, not from its parent's. One still waiting for its delay goes on waiting;
    /// - a child [only for the endcap](crate::ChildReport::endcap_only) is not stepped until a stop returns
    ///   `play_endcap`; then it gets [`start_endcap`](Sim::start_endcap) from 0, again at every further one. The
    ///   children below it get the same but keep their time, except those only for the endcap, which never start.
    pub fn stop_now(&mut self, mut stop: Stop) -> Stop {
        if std::mem::take(&mut self.frozen) {
            (stop.remove_all, stop.play_endcap) = (true, false);
        }
        self.cx.stopped = true;
        if !stop.remove_all && self.first_frame && !self.asleep {
            self.start();
        }
        self.stop_emitters(stop);
        if stop.remove_all {
            self.cx.particles.remove_all();
            self.cx.tell_places();
        }
        self.enter_endcap(stop.play_endcap);
        if stop.play_endcap {
            self.cx.time.endcap_start = self.cx.time.current;
        } else {
            stop.wake_on_stop = false;
        }
        self.cx.each_child(|c| {
            if stop.play_endcap && c.place.endcap_only {
                c.cx.time.current = 0.0;
                c.start_emitters(stop.infinite_only);
            } else {
                c.stop_now(stop);
            }
        });
        stop
    }

    /// Marks the system and all below it, except those that wait for a stop with an endcap (`4C510`).
    fn enter_endcap(&mut self, with_endcap: bool) {
        if with_endcap || !self.place.endcap_only {
            self.cx.time.in_endcap = true;
            self.cx.each_child(|c| c.enter_endcap(with_endcap));
        }
    }

    /// Starts a system that is a child only for the endcap once its parent is stopped, with the stop's `infinite_only`:
    /// it emits, and is in the endcap for as long as it runs. `from_zero` sets its time to 0. For systems played on their
    /// own; in an effect the stop of the parent does this.
    pub fn start_endcap(&mut self, infinite_only: bool, from_zero: bool) {
        self.cx.time.in_endcap = true;
        if from_zero {
            self.cx.time.current = 0.0;
        }
        self.start_emitters(infinite_only);
    }

    /// Whether the system was stopped and not started again since.
    pub fn is_stopped(&self) -> bool {
        self.cx.stopped
    }

    /// Whether nothing is alive and nothing will be emitted any more, here and below, when the game removes the effect
    /// (`4C430`). One whose emitters go on for ever is never finished unless stopped, nor is one whose particles nothing
    /// kills.
    pub fn is_finished(&self) -> bool {
        let idle = if self.asleep { self.living() == 0 } else { !self.first_frame && self.cx.time.current > 0.0 && self.living() == 0 };
        idle && self.emitters_finished()
            && (self.asleep && self.cx.time.current == f32::MIN || self.cx.children().all(|c| c.is_finished() || c.place.endcap_only && !c.cx.time.in_endcap))
    }

    /// Particles alive here and below.
    fn living(&self) -> usize {
        self.count() + self.cx.children().map(Sim::living).sum::<usize>()
    }

    /// Whether no emitter will emit again (`4C370`).
    pub fn emitters_finished(&self) -> bool {
        self.asleep && self.cx.time.current == f32::MIN
            || self.program.list(List::Emitters).all(|(i, f)| match (f.built.as_ref().map(|b| &b.role), self.states.get(i)) {
                (Some(Role::Emitter(e)), Some(s)) if !f.gate.is_disabled() => e.finished_with(s, &self.cx.time, f.gate.has_faded(self.cx.now())),
                _ => true,
            })
    }

    pub(crate) fn sleep(&mut self) {
        self.asleep = true;
        self.cx.time.current = f32::MIN;
    }

    /// Starts over at time 0 without particles, and out of the endcap (`3FCB0`), with all below it. The random counters run
    /// on, as in the engine, so the result differs; so does it with a child that has a delay, which does not come back.
    ///
    /// The hitboxes and bones stay those of the last step until time has moved on, as in the engine: what is born at time 0
    /// on a model that has moved since starts at its old place. A new `Sim` does not have this.
    pub fn restart(&mut self) {
        self.stops.clear();
        self.stop_now(Stop { remove_all: true, ..Stop::default() });
        self.reset();
        self.start_emitters(false);
    }

    // `3FCF0`, mode 2
    fn reset(&mut self) {
        self.cx.particles.clear();
        self.cx.time = Time { previous: 0.0, previous_dt: 0.0, endcap_start: 0.0, ..Time::default() };
        if self.place.endcap_only {
            self.cx.time.current = f32::MIN;
        }
        self.cx.points.restart();
        self.cx.emitted = Emitted::default();
        (self.cx.untimed, self.cx.held.unanswered, self.cx.models.unnumbered) = (false, false, false);
        (self.first_frame, self.frozen, self.ahead, self.settled) = (true, false, false, false);
        self.reset_functions();
        self.cx.each_child(Sim::reset);
    }

    /// Makes the functions begin anew here and below; time and particles stay (`3FCF0`, mode 0).
    pub(crate) fn restart_functions(&mut self) {
        let time = &mut self.cx.time;
        if self.place.endcap_only {
            time.current = f32::MIN;
        }
        time.restarted = if time.current == f32::MIN { 0.0 } else { time.current };
        time.in_endcap = false;
        self.cx.emitted = Emitted::default();
        self.frames = 0;
        self.reset_functions();
        self.cx.each_child(Sim::restart_functions);
    }

    fn reset_functions(&mut self) {
        self.cx.random.draw_slots(0);
        let program = Arc::clone(&self.program);
        for (f, state) in program.functions.iter().zip(&mut self.states) {
            self.cx.random.draw_slots_to(f.slots);
            if let Some(built) = &f.built {
                built.restart(state, &mut self.cx);
            }
        }
    }

    // The engine asks no gate here: one that is shut stops too.
    fn stop_emitters(&mut self, stop: Stop) {
        let program = Arc::clone(&self.program);
        for (i, f) in program.list(List::Emitters) {
            if let (Some(Role::Emitter(e)), Some(state)) = (f.built.as_ref().map(|b| &b.role), self.states.get_mut(i)) {
                e.stop_with(state, &mut self.cx, &stop);
            }
        }
    }

    // `4C7B0`
    pub(crate) fn start_emitters(&mut self, infinite_only: bool) {
        self.cx.stopped = false;
        let program = Arc::clone(&self.program);
        for (i, f) in program.list(List::Emitters) {
            if let (Some(Role::Emitter(e)), Some(state)) = (f.built.as_ref().map(|b| &b.role), self.states.get_mut(i)) {
                e.start_with(state, &mut self.cx, infinite_only);
            }
            self.simulate_again(&f.gate, &mut |_| None);
        }
        self.cx.each_child(|c| {
            if !c.place.endcap_only {
                c.start_emitters(infinite_only);
            }
        });
    }
}
