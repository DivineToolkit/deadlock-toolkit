// Turns some of the new particles round by their yaw.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_RandomYawFlip", list: List::Initializers, engine: &[0x151D90], notes: &[], build };

struct RandomYawFlip {
    percent: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::initializer(RandomYawFlip { percent: b.float_or("m_flPercent", 0.5)? }))
}

/// The engine adds half a turn to the remainder of the yaw by half a turn (`151E49`).
fn flipped(yaw: f32) -> f32 {
    (yaw % std::f32::consts::PI) + std::f32::consts::PI
}

impl Initializer for RandomYawFlip {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::YAW.set(), writes: Attribute::YAW.set(), ..Access::default() }
    }

    // No own form for groups.
    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        for i in new {
            if self.percent > cx.random.query() {
                let yaw = cx.particles.float(Attribute::YAW, i);
                cx.particles.set_float(Attribute::YAW, i, flipped(yaw));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 151E44..151E53, fmodf in the engine keeps the sign of the yaw.
    #[test]
    fn the_remainder_keeps_its_sign_before_half_a_turn_is_added() {
        use std::f32::consts::{FRAC_PI_2, PI};
        assert_eq!(flipped(0.0), PI);
        assert_eq!(flipped(1.0), 1.0 + PI);
        assert_eq!(flipped(-FRAC_PI_2), FRAC_PI_2);
        assert_eq!(flipped(PI), PI);
        assert_eq!(flipped(4.0), (4.0 - PI) + PI);
    }
}
