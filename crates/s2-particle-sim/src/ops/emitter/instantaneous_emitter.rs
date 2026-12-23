// Emits a number of particles once, at a time.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_InstantaneousEmitter",
    list: List::Emitters,
    engine: &[0x1052E0, 0x1043A0, 0x103A20, 0x1039B0, 0x1042A0, 0x103A80],
    notes: &[],
    build,
};

struct Burst {
    count: FloatValue,
    start: FloatValue,
    per_frame: i32,
    /// How many times that for each particle of the parent; -1 to leave the parent out.
    per_parent: FloatValue,
    /// How many times that for each event of the parent's particles, when it answers `events`.
    per_event: f32,
    events: Events,
    /// Emits what a snapshot holds, and no point has one here.
    from_snapshot: bool,
}

#[derive(Clone)]
struct Left {
    counted: bool,
    /// What the count was for an event, and with the factor.
    count: i32,
    per_event: f32,
    remaining: i32,
    start: f32,
    /// The time of the last restart, added to the start.
    offset: f32,
    stopped: bool,
    /// Whether it still emits once after a stop before the first step.
    last: bool,
}

impl Default for Left {
    fn default() -> Left {
        Left { counted: false, count: 0, per_event: 0.0, remaining: 0, start: -1.0, offset: 0.0, stopped: false, last: false }
    }
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let count = b.float_input("m_nParticlesToEmit")?;
    let start = b.float_input("m_flStartTime")?;
    let per_parent = b.float_input_or("m_flParentParticleScale", -1.0)?;
    let per_event = b.float("m_flInitFromKilledParentParticles")?;
    let events = Events::from_bits(b.choice("m_nEventType")?);
    let snapshot = b.int("m_nSnapshotControlPoint")?;
    b.expect("m_nSnapshotControlPoint", snapshot < 0);
    // These qualify the one above.
    b.ignore(&["m_strSnapshotSubset", "m_bResetSnapshotIndexOnChanges"]);
    let per_frame = match b.int("m_nMaxEmittedPerFrame")? {
        n if n < 0 => b.definition().max_particles as i32,
        n => n,
    };
    let events = if per_event > 0.0 { events } else { Events::NONE };
    Ok(Built::emitter(Burst { count, start, per_frame, per_parent, per_event, events, from_snapshot: snapshot >= 0 }))
}

impl Burst {
    // `1043A0`
    fn count(&self, left: &mut Left, cx: &mut StepCx) {
        if self.per_event > 0.0 {
            if !left.counted {
                left.counted = self.count.settles().is_some_and(|[end, _]| cx.time.current > end);
                left.count = truncate(self.count.collection(cx));
            }
            left.per_event = left.count as f32 * self.per_event;
            left.remaining = truncate(cx.event().len() as f32 * left.per_event);
            left.start = cx.time.current;
            return;
        }
        left.start = left.offset + self.start.collection(cx);
        if left.start <= cx.time.current && !left.counted {
            if self.from_snapshot {
                (left.counted, left.remaining) = (true, 0);
                return;
            }
            let mut times = 1.0;
            if let Some(parent) = cx.parent().map(|p| p.particles().len()) {
                let scale = self.per_parent.collection(cx);
                if scale != -1.0 {
                    times = parent as f32 * scale;
                }
            }
            (left.counted, left.remaining) = (true, truncate(times * self.count.collection(cx)).max(0));
        }
    }
}

impl Emitter for Burst {
    type State = Left;

    fn access(&self) -> Access {
        Access { writes: Attribute::CREATION_TIME.set(), ..Access::default() }
    }

    fn emit(&self, left: &mut Left, cx: &mut StepCx, strength: f32) -> Range<usize> {
        let none = cx.particles.len()..cx.particles.len();
        if left.stopped && !left.last {
            return none;
        }
        self.count(left, cx);
        left.last = false;
        cx.set_per_event(left.per_event);
        if left.start > cx.time.current || left.remaining == 0 {
            return none;
        }
        let n = self.per_frame.min(left.remaining);
        left.remaining -= n;
        // Particles that find no room are lost, not kept for later.
        cx.create(usize::try_from(truncate(n as f32 * strength)).unwrap_or(0), left.start)
    }

    fn finished(&self, left: &Left, time: &Time, faded: bool) -> bool {
        if !left.stopped && !left.counted {
            return false;
        }
        left.stopped || left.remaining == 0 || faded || time.in_endcap && time.current > left.start + 2.0
    }

    fn restart(&self, left: &mut Left, cx: &mut StepCx) {
        *left = Left { offset: if cx.is_endcap_only() { 0.0 } else { cx.time.current }, ..Left::default() };
    }

    fn events(&self) -> Events {
        self.events
    }

    fn stop(&self, left: &mut Left, cx: &mut StepCx, stop: &Stop) {
        if stop.infinite_only {
            return;
        }
        left.stopped = true;
        if !stop.remove_all && cx.time.current == 0.0 {
            self.count(left, cx);
            left.last = left.remaining != 0 && left.start == 0.0;
        }
    }

    fn start(&self, left: &mut Left, cx: &mut StepCx, infinite_only: bool) {
        if !infinite_only {
            self.count(left, cx);
            left.stopped = false;
        }
    }

    // `103A80`: all of the time, however long.
    fn skipped(&self, left: &mut Left, cx: &mut StepCx, to: f32) {
        if left.offset + self.start.collection(cx) < to {
            cx.simulate_from(cx.time.current - to);
        }
    }
}
