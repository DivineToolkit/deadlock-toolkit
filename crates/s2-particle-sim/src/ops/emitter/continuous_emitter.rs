// Emits particles all the time, at a rate.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_ContinuousEmitter",
    list: List::Emitters,
    engine: &[0x107890, 0x107730, 0x105870, 0x1057C0, 0x105A50, 0x1059A0, 0x1059E0, 0x106540, 0x38CF90],
    notes: &[],
    build,
};

struct Stream {
    rate: FloatValue,
    duration: FloatValue,
    start: FloatValue,
    /// How long after the start the rate stops changing, when that is known.
    settled: Option<f32>,
    /// Whether the rate may stay above 0 for ever.
    endless: bool,
    /// By how much each particle of the parent raises the rate, if at all; without a parent a plain factor.
    per_parent: Option<f32>,
    /// Emits one for each event of the parent's particles, and only then.
    events: Events,
    per_update: i32,
    force_first: bool,
    force_last: bool,
    /// The rate counts for each entry of the snapshot at this point; the point is `None` when there can be none.
    per_entry: Option<Option<usize>>,
}

#[derive(Clone)]
struct Flow {
    /// Particles due since the start, with the fraction not born yet.
    due: f64,
    /// Those taken out of it, also when there was no room for them.
    taken: i32,
    /// `NOT_YET` before the first run.
    start: f32,
    /// The time of the last restart, added to the start.
    offset: f32,
    duration: f32,
    stopped: bool,
    /// Whether it still emits once after the stop.
    last: bool,
}

const NOT_YET: f32 = -1.0;

impl Default for Flow {
    fn default() -> Flow {
        Flow { due: 0.0, taken: 0, start: NOT_YET, offset: 0.0, duration: 0.0, stopped: false, last: false }
    }
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let rate = b.float_input("m_flEmitRate")?;
    let duration = b.float_input("m_flEmissionDuration")?;
    let start = b.float_input("m_flStartTime")?;
    // From version 2 on the engine sets it to 0.
    let scale = b.float_or("m_flEmissionScale", 0.0)?;
    let old = b.definition().behavior_version < 2;
    b.expect("m_flEmissionScale", !old || scale <= 0.0);
    let per_parent = b.float("m_flScalePerParentParticle")?;
    let answers = b.bool("m_bInitFromKilledParentParticles")?;
    let events = Events::from_bits(b.choice("m_nEventType")?);
    let snapshot = b.int("m_nSnapshotControlPoint")?;
    // No file names the parts of its snapshot, and an unknown part has no entries.
    let named = !b.text("m_strSnapshotSubset")?.is_empty();
    let settled = rate.settles();
    Ok(Built::emitter(Stream {
        settled: settled.map(|[end, _]| end),
        endless: settled.is_none_or(|[_, last]| last > 0.0),
        rate,
        duration,
        start,
        per_parent: Some(per_parent).filter(|n| *n > 0.0),
        events: if answers { events } else { Events::NONE },
        per_update: b.int("m_nLimitPerUpdate")?,
        force_first: b.bool("m_bForceEmitOnFirstUpdate")?,
        force_last: b.bool("m_bForceEmitOnLastUpdate")?,
        per_entry: (snapshot >= 0).then(|| usize::try_from(snapshot).ok().filter(|_| !named)),
    }))
}

impl Stream {
    // `106540`
    fn catch_up(&self, flow: &mut Flow, cx: &mut StepCx, to: f32, started_again: bool) {
        let ends = flow.duration != 0.0 || !self.endless;
        if started_again && !ends && !cx.time.in_endcap {
            return;
        }
        let start = flow.offset + self.start.collection(cx);
        let now = cx.time.current;
        if start >= to || !self.events.is_empty() {
            return;
        }
        // `106AC4`, `3F560`: evaluated for nothing but their draws.
        self.rate.collection_since(cx, start);
        cx.ask_gate();
        let since = if ends { start.max(now - to) } else { now - to };
        let mut from = now - (now - since).min(4.0);
        if started_again {
            from = from.max(now - cx.unseen_before_sleep());
        }
        cx.simulate_from(from);
    }

    fn never_ends(&self, flow: &Flow) -> bool {
        flow.duration == 0.0 && self.endless
    }
}

impl Emitter for Stream {
    type State = Flow;

    fn access(&self) -> Access {
        Access { writes: Attribute::CREATION_TIME.set(), ..Access::default() }
    }

    fn emit(&self, flow: &mut Flow, cx: &mut StepCx, strength: f32) -> Range<usize> {
        let none = cx.particles.len()..cx.particles.len();
        let start = flow.offset + self.start.collection(cx);
        flow.duration = self.duration.collection(cx);
        flow.start = start;
        if start > cx.time.current {
            return none;
        }
        // `107890`: the rate counts the system's age from the start.
        let mut rate = strength * self.rate.collection_since(cx, start);
        if rate <= 0.0 {
            return none;
        }
        if let Some(n) = self.per_parent {
            rate *= cx.parent().map_or(1.0, |p| p.particles().len() as f32) * n;
        }
        let answers = !self.events.is_empty();
        if let (Some(point), false) = (self.per_entry, answers) {
            rate *= point.and_then(|p| cx.snapshot(p)).map_or(0, |s| s.count()) as f32;
        }
        if answers {
            cx.set_per_event(1.0);
            if cx.event().is_empty() {
                return none;
            }
        } else if rate <= 0.0 || self.finished(flow, &cx.time, false) {
            // The gate has seen to the fade out.
            return none;
        }

        let lasting = match self.settled {
            Some(end) if !self.endless && flow.duration == 0.0 => end,
            Some(end) if !self.endless => flow.duration.min(end),
            _ => flow.duration,
        };
        let (mut from, mut to) = (f64::from(cx.time.previous), f64::from(cx.time.current));
        // Without an end the whole step counts, even the part before the start.
        if flow.duration != 0.0 || !self.endless {
            from = from.max(start.into());
            to = to.min((start + lasting).into());
        }
        let mut elapsed = (to - from).min(cx.time.dt.into());
        if answers {
            // The rate only says whether, and all are born at once.
            if flow.duration != 0.0 || !self.endless {
                to = to.max(start.into());
            }
            (from, elapsed) = (to, 0.0);
            flow.due += cx.event().len() as f64;
        } else {
            flow.due += (f64::from(rate) * elapsed).max(0.0);
        }

        let mut n = ((flow.due + f64::from(0.001_f32)).floor() as i64 as i32).wrapping_sub(flow.taken).max(0);
        if self.force_first && cx.time.current - cx.time.dt == 0.0 {
            n = n.max(1);
        }
        if std::mem::take(&mut flow.last) {
            n = n.max(1);
        }
        if self.per_update > 0 {
            n = n.min(self.per_update);
        }
        flow.taken = flow.taken.wrapping_add(n);
        let n = usize::try_from(n).unwrap_or(0).min(cx.particles.capacity() - cx.particles.len());
        if n == 0 {
            return none;
        }

        let step = (elapsed / n as f64) as f32;
        let mut born = (f64::from(step) + from) as f32;
        let new = cx.create(n, born);
        for i in new.clone() {
            cx.particles.set_float(Attribute::CREATION_TIME, i, born.min(to as f32));
            born += step;
        }
        new
    }

    fn finished(&self, flow: &Flow, time: &Time, faded: bool) -> bool {
        if flow.stopped && !flow.last {
            return true;
        }
        if flow.start == NOT_YET {
            return time.in_endcap && time.current > 2.0;
        }
        let over = flow.duration != 0.0 && time.current - time.dt > flow.duration + flow.start;
        !self.events.is_empty() || over || faded || !self.endless && self.settled.is_some_and(|end| time.current > end + flow.start)
    }

    fn restart(&self, flow: &mut Flow, cx: &mut StepCx) {
        // An endless one goes on where it was, its fraction too.
        if !self.never_ends(flow) {
            let start = cx.time.current + self.start.collection(cx);
            *flow = Flow { start, offset: cx.time.current, duration: self.duration.collection(cx), stopped: flow.stopped, last: flow.last, ..Flow::default() };
        }
    }

    fn events(&self) -> Events {
        self.events
    }

    // A last emission that finds the rate at 0 or the gate shut is still to come, and keeps the system from finishing.
    fn stop(&self, flow: &mut Flow, _cx: &mut StepCx, stop: &Stop) {
        if !stop.infinite_only || self.never_ends(flow) {
            flow.stopped = true;
            flow.last |= self.force_last;
        }
    }

    fn start(&self, flow: &mut Flow, cx: &mut StepCx, infinite_only: bool) {
        if !infinite_only || self.never_ends(flow) {
            flow.stopped = false;
            self.catch_up(flow, cx, cx.time.current, true);
        }
    }

    fn skipped(&self, flow: &mut Flow, cx: &mut StepCx, to: f32) {
        self.catch_up(flow, cx, to, false);
    }
}
