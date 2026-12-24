// Gives every particle the velocity that a transform's position spells out.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RemapTransformToVelocity", list: List::Operators, engine: &[0x200850], notes: &[], build };

struct Remap {
    transform: TransformValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Remap { transform: b.transform("m_TransformInput")? }))
}

/// The velocity lives in the previous position.
fn behind(position: [f32; 3], velocity: [f32; 3], dt: f32) -> [f32; 3] {
    std::array::from_fn(|i| position[i] - velocity[i] * dt)
}

impl Operator for Remap {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let velocity = self.transform.at(&cx.points, &cx.time, cx.time.current).position;
        for i in 0..cx.particles.len() {
            let position = cx.particles.vector(Attribute::POSITION, i);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, behind(position, velocity, cx.time.dt));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2008E9 to 200901, 200957 to 200969
    #[test]
    fn steps_back_by_the_velocity() {
        assert_eq!(behind([1.0, 2.0, 3.0], [2.0, 4.0, -8.0], 0.5), [0.0, 0.0, 7.0]);
    }

    #[test]
    fn a_step_of_no_length_stands_still() {
        assert_eq!(behind([1.0, 2.0, 3.0], [100.0; 3], 0.0), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn no_velocity_stands_still() {
        assert_eq!(behind([-1.0, 0.0, 5.0], [0.0; 3], 0.1), [-1.0, 0.0, 5.0]);
    }
}
