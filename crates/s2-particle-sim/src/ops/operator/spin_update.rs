// Turns each particle by its own rotation speed.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SpinUpdate", list: List::Operators, engine: &[0x1DB500], notes: &[], build };

struct SpinUpdate;

fn build(_: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(SpinUpdate))
}

/// The rotation after a step of `dt`, for a particle of `age`.
fn turned(rotation: f32, speed: f32, age: f32, dt: f32, strength: f32) -> f32 {
    // One born within the step turns for as long as it has lived.
    let time = if dt < age { dt } else { age };
    time * strength * speed + rotation
}

impl Operator for SpinUpdate {
    type State = ();

    fn access(&self) -> Access {
        Access {
            reads: Attribute::ROTATION.set() | Attribute::ROTATION_SPEED.set() | Attribute::CREATION_TIME.set(),
            writes: Attribute::ROTATION.set(),
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        for i in 0..cx.particles.lanes() {
            let speed = cx.particles.float(Attribute::ROTATION_SPEED, i);
            let v = turned(cx.particles.float(Attribute::ROTATION, i), speed, cx.age(i), cx.time.dt, strength);
            cx.particles.set_float(Attribute::ROTATION, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1DB5C0
    #[test]
    fn speed_times_the_step() {
        assert_eq!(turned(1.0, 3.0, 2.0, 0.5, 1.0), 2.5);
        assert_eq!(turned(1.0, -3.0, 2.0, 0.5, 1.0), -0.5);
        assert_eq!(turned(1.0, 3.0, 2.0, 0.5, 0.5), 1.75);
        // Nothing wraps the angle.
        assert_eq!(turned(6.0, 4.0, 2.0, 0.5, 1.0), 8.0);
    }

    // 1DB5CC
    #[test]
    fn a_younger_particle_turns_for_its_age() {
        assert_eq!([turned(1.0, 8.0, 0.25, 0.5, 1.0), turned(1.0, 8.0, 0.0, 0.5, 1.0)], [3.0, 1.0]);
    }
}
