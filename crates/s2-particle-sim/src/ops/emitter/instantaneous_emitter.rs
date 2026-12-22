// Emits a number of particles once, at a time.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_InstantaneousEmitter", list: List::Emitters, engine: &[0x1052E0, 0x1043A0, 0x103A20, 0x1039B0, 0x1042A0], notes: &[], build };

struct Burst {
    count: FloatValue,
    start: FloatValue,
    per_frame: i32,
}

#[derive(Clone)]
struct Left {
    counted: bool,
    remaining: i32,
    start: f32,
    stopped: bool,
    /// Whether it still emits once after a stop before the first step.
    last: bool,
}

impl Default for Left {
    fn default() -> Left {
        Left { counted: false, remaining: 0, start: -1.0, stopped: false, last: false }
    }
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let count = b.float_input("m_nParticlesToEmit")?;
    let start = b.float_input("m_flStartTime")?;
    // Only matters in a child system, which has a parent to count.
    b.float_input_or("m_flParentParticleScale", -1.0)?;
    let from_killed = b.float("m_flInitFromKilledParentParticles")?;
    b.expect("m_flInitFromKilledParentParticles", from_killed == 0.0);
    let snapshot = b.int("m_nSnapshotControlPoint")?;
    b.expect("m_nSnapshotControlPoint", snapshot < 0);
    // These qualify the two above.
    b.ignore(&["m_nEventType", "m_strSnapshotSubset", "m_bResetSnapshotIndexOnChanges"]);
    let per_frame = match b.int("m_nMaxEmittedPerFrame")? {
        n if n < 0 => b.definition().max_particles as i32,
        n => n,
    };
    Ok(Built::emitter(Burst { count, start, per_frame }))
}

impl Burst {
    // `1043A0`
    fn count(&self, left: &mut Left, cx: &mut StepCx) {
        left.start = self.start.collection(cx);
        if left.start <= cx.time.current && !left.counted {
            (left.counted, left.remaining) = (true, truncate(self.count.collection(cx)).max(0));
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
}
