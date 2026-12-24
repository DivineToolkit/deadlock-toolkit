// Kills the particles there are too many of, at once or after a delay.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_DecayMaintainCount", list: List::Operators, engine: &[0x1D8230, 0x124A00], notes: &[], build };

struct Trim {
    count: i32,
    /// As many as the snapshot here has entries, if there is one.
    snapshot: Option<usize>,
    /// Of a part of the snapshot, which none has.
    named: bool,
    scale: FloatValue,
    /// How long a particle too many still lives.
    delay: f32,
    /// Whether particles also die of age.
    lifespan: bool,
    newest: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Trim {
        count: b.int("m_nParticlesToMaintain")?,
        snapshot: usize::try_from(b.int("m_nSnapshotControlPoint")?).ok(),
        named: !b.text("m_strSnapshotSubset")?.is_empty(),
        scale: b.float_input("m_flScale")?,
        delay: b.float("m_flDecayDelay")?,
        lifespan: b.bool("m_bLifespanDecay")?,
        newest: b.bool("m_bKillNewest")?,
    }))
}

impl Trim {
    fn target(&self, cx: &mut StepCx) -> i32 {
        let count = match self.snapshot.and_then(|p| cx.snapshot(p)) {
            Some(_) if self.named => 0,
            Some(s) => i32::try_from(s.count()).unwrap_or(i32::MAX),
            None => self.count,
        };
        truncate(count as f32 * self.scale.collection(cx))
    }
}

impl Operator for Trim {
    /// How many wait for the end of their delay; those have a negative lifetime.
    type State = i32;

    fn access(&self) -> Access {
        Access { reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(), writes: Attribute::LIFETIME.set(), keep_order: true, ..Access::default() }
    }

    fn run(&self, waiting: &mut i32, cx: &mut StepCx, _: f32) {
        let target = self.target(cx);
        let count = cx.particles.len();
        let alive = i32::try_from(count).unwrap_or(i32::MAX);
        let mut excess = if alive > target { alive.wrapping_sub(target).wrapping_sub(*waiting) } else { 0 };
        let mut dead = Vec::new();
        for n in 0..count {
            let i = if self.newest { count - 1 - n } else { n };
            let life = cx.particles.float(Attribute::LIFETIME, i);
            let mortal = self.lifespan || self.delay != 0.0 && life < 0.0;
            if mortal && cx.age(i) > life.abs() {
                dead.push(i);
                *waiting = (*waiting - 1).max(0);
            } else if excess > 0 && life >= 0.0 {
                if self.delay == 0.0 {
                    dead.push(i);
                } else {
                    let born = cx.particles.float(Attribute::CREATION_TIME, i);
                    cx.particles.set_float(Attribute::LIFETIME, i, -((self.delay + cx.time.current) - born));
                    *waiting += 1;
                }
            } else {
                continue;
            }
            excess = excess.wrapping_sub(1);
        }
        if self.newest {
            dead.reverse();
        }
        for i in dead {
            cx.kill(i);
        }
    }
}
