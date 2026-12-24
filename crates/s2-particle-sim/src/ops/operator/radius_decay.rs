// Kills particles that have shrunk away.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RadiusDecay", list: List::Operators, engine: &[0x1D7C30, 0x143F20], notes: &[], build };

struct RadiusDecay {
    least: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(RadiusDecay { least: b.float("m_flMinRadius")? }))
}

fn shrunk(radius: f32, least: f32) -> bool {
    radius <= least
}

impl Operator for RadiusDecay {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::RADIUS.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        for i in 0..cx.particles.len() {
            if shrunk(cx.particles.float(Attribute::RADIUS, i), self.least) {
                cx.kill(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1D7D40
    #[test]
    fn dead_at_the_least_radius() {
        assert!(shrunk(1.0, 1.0));
        assert!(shrunk(0.5, 1.0));
        assert!(!shrunk(1.5, 1.0));
    }

    #[test]
    fn what_is_no_number_lives() {
        assert!(!shrunk(f32::NAN, 1.0));
    }

    #[test]
    fn a_negative_least_keeps_an_empty_particle() {
        assert!(!shrunk(0.0, -1.0));
    }
}
