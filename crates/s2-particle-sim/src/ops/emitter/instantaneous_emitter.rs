// Emits a number of particles once, at a time.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_InstantaneousEmitter", list: List::Emitters, engine: &[0x1052E0, 0x1043A0, 0x103A20], notes: &[], build };

struct Burst {
    count: FloatValue,
    start: FloatValue,
    per_frame: i32,
}

#[derive(Clone, Default)]
struct Left {
    counted: bool,
    remaining: i32,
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

impl Emitter for Burst {
    type State = Left;

    fn access(&self) -> Access {
        Access { writes: Attribute::CREATION_TIME.set(), ..Access::default() }
    }

    fn emit(&self, left: &mut Left, cx: &mut StepCx, strength: f32) -> Range<usize> {
        let none = cx.particles.len()..cx.particles.len();
        let start = self.start.collection(cx);
        if start > cx.time.current {
            return none;
        }
        if !left.counted {
            *left = Left { counted: true, remaining: truncate(self.count.collection(cx)) };
        }
        if left.remaining == 0 {
            return none;
        }
        let n = self.per_frame.min(left.remaining);
        left.remaining -= n;
        // Particles that find no room are lost, not kept for later.
        cx.create(usize::try_from(truncate(n as f32 * strength)).unwrap_or(0), start)
    }

    fn finished(&self, left: &Left, _time: &Time, _faded: bool) -> bool {
        left.counted && left.remaining <= 0
    }
}
