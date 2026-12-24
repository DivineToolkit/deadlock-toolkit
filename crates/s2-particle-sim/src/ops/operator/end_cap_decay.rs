// In the endcap, removes the particles the endcap has outlived.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_EndCapDecay", list: List::Operators, engine: &[0x1D7450], notes: &[], build };

struct EndCapDecay;

fn build(_: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(EndCapDecay))
}

/// The engine takes the endcap's start from the time twice.
fn dies(life: f32, now: f32, endcap_start: f32) -> bool {
    life <= 0.0 || life <= (now - endcap_start) - endcap_start
}

impl Operator for EndCapDecay {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::LIFETIME.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        if !cx.time.in_endcap {
            return;
        }
        for i in 0..cx.particles.len() {
            if dies(cx.particles.float(Attribute::LIFETIME, i), cx.time.current, cx.time.endcap_start) {
                cx.kill(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1801D7596
    #[test]
    fn a_life_the_endcap_has_passed_ends() {
        assert!(dies(1.0, 1.5, 0.25));
        assert!(!dies(1.5, 1.5, 0.25));
    }

    #[test]
    fn the_start_counts_twice() {
        assert!(!dies(1.0, 3.0, 1.5));
    }

    #[test]
    fn no_lifetime_ends_at_once() {
        assert!(dies(0.0, 0.0, 0.0));
    }
}
