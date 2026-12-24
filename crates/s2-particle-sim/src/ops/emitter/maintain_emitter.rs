// Keeps a number of particles alive: it emits one for every one short of it.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_MaintainEmitter", list: List::Emitters, engine: &[0x10BAA0, 0x10A900, 0x10A1B0, 0x10A180, 0x10A190, 0x10A720], notes: &[], build };

struct Keep {
    count: FloatValue,
    /// As many as the snapshot here has entries, if there is one.
    snapshot: Option<usize>,
    /// Of a part of the snapshot, which none has.
    named: bool,
    scale: FloatValue,
    duration: FloatValue,
    start: f32,
    /// The most to emit per second; 0 or less to fill up at once.
    rate: f32,
    at_once: bool,
    final_emit: bool,
}

#[derive(Clone)]
struct Held {
    target: i32,
    /// The time of the last restart, added to the start.
    offset: f32,
    /// The part of a particle the rate has not given yet.
    part: f32,
    duration: f32,
    stopped: bool,
    /// Whether it still emits once after the stop.
    last: bool,
}

impl Default for Held {
    fn default() -> Held {
        Held { target: 0, offset: 0.0, part: 0.0, duration: 0.0, stopped: false, last: false }
    }
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let count = b.float_input("m_nParticlesToMaintain")?;
    let scale = b.float_input("m_flScale")?;
    let duration = b.float_input("m_flEmissionDuration")?;
    let snapshot = usize::try_from(b.int("m_nSnapshotControlPoint")?).ok();
    let named = !b.text("m_strSnapshotSubset")?.is_empty();
    Ok(Built::emitter(Keep {
        count,
        snapshot,
        named,
        scale,
        duration,
        start: b.float("m_flStartTime")?,
        rate: b.float("m_flEmissionRate")?,
        at_once: b.bool("m_bEmitInstantaneously")?,
        final_emit: b.bool("m_bFinalEmitOnStop")?,
    }))
}

impl Keep {
    // `10A900`
    fn target(&self, held: &mut Held, cx: &mut StepCx) {
        let mut count = truncate(self.count.collection(cx));
        if let Some(s) = self.snapshot.and_then(|p| cx.snapshot(p)) {
            count = if self.named { 0 } else { i32::try_from(s.count()).unwrap_or(i32::MAX) };
        }
        held.duration = self.duration.collection(cx);
        held.target = truncate(count as f32 * self.scale.collection(cx)).max(0);
    }

    // `10BAA0`: how many to emit now.
    fn due(&self, held: &mut Held, alive: i32, room: i32, dt: f32) -> i32 {
        let mut n = held.target - alive;
        if self.rate > 0.0 {
            let allowed = (n as f32).min(self.rate * dt).max(0.0) + held.part;
            n = truncate(allowed);
            held.part = allowed - n as f32;
        }
        n.min(room).max(0)
    }
}

impl Emitter for Keep {
    type State = Held;

    fn access(&self) -> Access {
        Access { writes: Attribute::CREATION_TIME.set(), ..Access::default() }
    }

    fn emit(&self, held: &mut Held, cx: &mut StepCx, _strength: f32) -> Range<usize> {
        let none = cx.particles.len()..cx.particles.len();
        if held.stopped && !held.last {
            return none;
        }
        if std::mem::take(&mut held.last) {
            held.stopped = true;
        }
        let from = held.offset + self.start;
        if from > cx.time.current {
            return none;
        }
        self.target(held, cx);
        let alive = i32::try_from(cx.particles.len()).unwrap_or(i32::MAX);
        if alive >= held.target || held.target <= 0 {
            return none;
        }
        held.duration = self.duration.collection(cx);
        if held.duration != 0.0 && cx.time.current - cx.time.dt > held.duration + self.start {
            return none;
        }
        let room = i32::try_from(cx.particles.capacity() - cx.particles.len()).unwrap_or(i32::MAX);
        let n = self.due(held, alive, room, cx.time.dt);
        if n == 0 {
            return none;
        }
        let now = cx.time.current;
        let mut born = cx.time.previous.max(from);
        let step = if !self.at_once || self.rate > 0.0 { (now - born) / n as f32 } else { 0.0 };
        let new = cx.create(n as usize, born);
        for i in new.clone() {
            born = born.min(now);
            cx.particles.set_float(Attribute::CREATION_TIME, i, born);
            born += step;
        }
        new
    }

    // `10A720`
    fn finished(&self, held: &Held, time: &Time, faded: bool) -> bool {
        held.stopped && !held.last || faded || held.duration != 0.0 && time.current - time.dt > held.duration + self.start
    }

    fn restart(&self, held: &mut Held, cx: &mut StepCx) {
        held.offset = cx.time.current;
        (held.stopped, held.last) = (false, false);
        held.duration = self.duration.collection(cx);
        held.part = 0.0;
    }

    // `10A190`
    fn stop(&self, held: &mut Held, _cx: &mut StepCx, _stop: &Stop) {
        held.part = 0.0;
        if self.final_emit {
            held.last = true;
        } else {
            held.stopped = true;
        }
    }

    // `10A180`
    fn start(&self, held: &mut Held, _cx: &mut StepCx, _infinite_only: bool) {
        (held.stopped, held.last) = (false, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keep(rate: f32) -> Keep {
        let zero = FloatValue::from(0.0);
        Keep { count: zero.clone(), snapshot: None, named: false, scale: zero.clone(), duration: zero, start: 0.0, rate, at_once: false, final_emit: false }
    }

    #[test]
    fn it_fills_up_to_the_target_within_the_room() {
        let mut held = Held { target: 10, ..Held::default() };
        assert_eq!(keep(0.0).due(&mut held, 4, 100, 0.1), 6);
        assert_eq!(keep(0.0).due(&mut held, 4, 2, 0.1), 2);
        assert_eq!(keep(0.0).due(&mut held, 12, 100, 0.1), 0);
    }

    // 10BAA0: the part of a particle the rate leaves is kept for the next step.
    #[test]
    fn a_rate_carries_its_fraction() {
        let mut held = Held { target: 10, ..Held::default() };
        let keep = keep(15.0);
        assert_eq!((keep.due(&mut held, 0, 100, 0.1), held.part), (1, 0.5));
        assert_eq!((keep.due(&mut held, 1, 100, 0.1), held.part), (2, 0.0));
    }
}
