// Kills particles that have faded out.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_AlphaDecay", list: List::Operators, engine: &[0x1D79C0, 0x1D7990, 0x1D79A0], notes: &[], build };

struct AlphaDecay {
    least: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let least = b.float("m_flMinAlpha")?;
    Ok(Built::operator(AlphaDecay { least: least.max(0.0) }))
}

/// Both alphas multiplied, against the least one and a hair.
fn faded(alpha: f32, second: f32, least: f32) -> bool {
    alpha * second <= least + f32::EPSILON
}

impl Operator for AlphaDecay {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::ALPHA.set() | Attribute::ALPHA2.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        for i in 0..cx.particles.len() {
            if faded(cx.particles.float(Attribute::ALPHA, i), cx.particles.float(Attribute::ALPHA2, i), self.least) {
                cx.kill(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1D7B00: the product of the two, less than or equal.
    #[test]
    fn dead_at_the_least_alpha() {
        assert!(faded(0.5, 0.5, 0.25));
        assert!(!faded(0.5, 0.75, 0.25));
        assert!(faded(0.0, 1.0, 0.0));
    }

    #[test]
    fn a_hair_above_none_still_counts_as_none() {
        assert!(faded(f32::EPSILON, 1.0, 0.0));
        assert!(!faded(f32::EPSILON * 2.0, 1.0, 0.0));
    }

    #[test]
    fn what_is_no_number_lives() {
        assert!(!faded(f32::NAN, 1.0, 0.0));
    }
}
