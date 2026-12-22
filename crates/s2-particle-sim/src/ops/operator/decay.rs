// Kills particles at the end of their life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_Decay", list: List::Operators, engine: &[0x1D5600, 0x1D55E0], notes: &[], build };

struct Decay {
    rope: bool,
    keep_order: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Decay { rope: b.bool("m_bRopeDecay")?, keep_order: b.bool("m_bForcePreserveParticleOrder")? }))
}

impl Operator for Decay {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(), keep_order: self.keep_order, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let count = cx.particles.len();
        for i in 0..count {
            let life = |i: usize| cx.particles.float(Attribute::LIFETIME, i);
            let dead = if self.rope {
                // A rope keeps a point until its next two are dead as well.
                (i..i + 3).map(|j| j.min(count - 1)).all(|j| cx.age(j) > life(j))
            } else {
                life(i) <= 0.0 || life(i) <= cx.age(i)
            };
            if dead {
                cx.kill(i);
            }
        }
    }
}
