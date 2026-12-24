// Emits a number of particles once, at a time.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::snapshot::{stored, Snapshot};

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
    snapshot: Option<FromSnapshot>,
}

/// Emits as many as a snapshot at the point has entries, each when its `creation_time` says.
struct FromSnapshot {
    /// `None` when there can be none.
    point: Option<usize>,
    /// Starts anew for a snapshot of another version, and then looks at each only once.
    by_version: bool,
}

#[derive(Clone)]
struct Left {
    counted: bool,
    /// What the count was for an event, and with the factor.
    count: i32,
    per_event: f32,
    remaining: i32,
    /// The next entry of the snapshot.
    entry: usize,
    /// The version of the snapshot it began with last.
    seen: Option<i32>,
    start: f32,
    /// The time of the last restart, added to the start.
    offset: f32,
    stopped: bool,
    /// Whether it still emits once after a stop before the first step.
    last: bool,
}

impl Default for Left {
    fn default() -> Left {
        Left { counted: false, count: 0, per_event: 0.0, remaining: 0, entry: 0, seen: None, start: -1.0, offset: 0.0, stopped: false, last: false }
    }
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let count = b.float_input("m_nParticlesToEmit")?;
    let mut start = b.float_input("m_flStartTime")?;
    let per_parent = b.float_input_or("m_flParentParticleScale", -1.0)?;
    let per_event = b.float("m_flInitFromKilledParentParticles")?;
    let events = Events::from_bits(b.choice("m_nEventType")?);
    let snapshot = b.int("m_nSnapshotControlPoint")?;
    let by_version = b.bool("m_bResetSnapshotIndexOnChanges")?;
    if by_version {
        // `1037E0`
        start = 0.0.into();
    }
    // No file names the parts of its snapshot, and an unknown part has no entries.
    let named = !b.text("m_strSnapshotSubset")?.is_empty();
    let snapshot = (snapshot >= 0).then(|| FromSnapshot { point: usize::try_from(snapshot).ok().filter(|_| !named), by_version });
    let per_frame = match b.int("m_nMaxEmittedPerFrame")? {
        n if n < 0 => b.definition().max_particles as i32,
        n => n,
    };
    let events = if per_event > 0.0 { events } else { Events::NONE };
    Ok(Built::emitter(Burst { count, start, per_frame, per_parent, per_event, events, snapshot }))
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
        if let Some(from) = &self.snapshot {
            if left.start <= cx.time.current && (!left.counted || from.by_version) {
                self.count_entries(from, left, cx);
            }
            return;
        }
        if left.start <= cx.time.current && !left.counted {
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

impl Burst {
    fn count_entries(&self, from: &FromSnapshot, left: &mut Left, cx: &mut StepCx) {
        let Some(snapshot) = from.point.and_then(|p| cx.snapshot(p)).cloned() else {
            (left.counted, left.remaining) = (true, 0);
            return;
        };
        if from.by_version {
            let version = from.point.and_then(|p| cx.snapshot_version(p));
            if left.seen == version {
                return;
            }
            (left.seen, left.entry) = (version, 0);
            left.start = cx.time.current + self.start.collection(cx);
        }
        let count = snapshot.count();
        let born = |i| time_of(&snapshot, i);
        if born(0).is_none() {
            (left.counted, left.remaining) = (true, i32::try_from(count).unwrap_or(i32::MAX));
        } else if left.entry < count {
            let since = cx.time.current - left.offset;
            let due = (left.entry..count).take_while(|i| born(*i).is_none_or(|t| t <= since)).count();
            left.remaining += i32::try_from(due).unwrap_or(0);
            left.counted = false;
        } else {
            (left.counted, left.remaining) = (true, 0);
        }
    }
}

fn time_of(snapshot: &Snapshot, entry: usize) -> Option<f32> {
    match stored(snapshot, Attribute::CREATION_TIME, Attribute::CREATION_TIME, entry) {
        Some(Cell::Float(t)) => Some(t),
        _ => None,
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
        let new = cx.create(usize::try_from(truncate(n as f32 * strength)).unwrap_or(0), left.start);
        if let Some(snapshot) = self.snapshot.as_ref().and_then(|s| s.point).and_then(|p| cx.snapshot(p)).cloned() {
            for i in new.clone() {
                let Some(t) = time_of(&snapshot, left.entry) else { break };
                cx.particles.set_float(Attribute::CREATION_TIME, i, left.start + t);
                left.entry += 1;
            }
        }
        new
    }

    fn finished(&self, left: &Left, time: &Time, faded: bool) -> bool {
        if !left.stopped && !left.counted || self.snapshot.as_ref().is_some_and(|s| s.by_version) {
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
