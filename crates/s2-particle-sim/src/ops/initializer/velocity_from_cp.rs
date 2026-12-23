// Starts each new particle moving by one vector, turned by a transform and measured by the frame.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_VelocityFromCP", list: List::Initializers, engine: &[0x14DF70, 0x14DB50], notes: &[], build };

struct FromPoint {
    velocity: VectorValue,
    transform: TransformValue,
    scale: f32,
    direction_only: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let velocity = b.vector_input("m_velocityInput")?;
    let transform = b.transform("m_transformInput")?;
    let scale = b.float("m_flVelocityScale")?;
    let direction_only = b.bool("m_bDirectionOnly")?;
    Ok(Built::initializer(FromPoint { velocity, transform, scale, direction_only }))
}

/// The way every particle of a batch goes in one frame.
fn step(velocity: Vec3, direction_only: bool, seconds: f32, scale: f32) -> Vec3 {
    let velocity = if direction_only { math::unit(velocity) } else { velocity };
    math::scale(math::scale(velocity, seconds), scale)
}

impl Initializer for FromPoint {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::PREVIOUS_POSITION.set(), writes: Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let velocity = self.velocity.collection(cx);
        // As the point stands now, whenever the particle was born.
        let velocity = math::rotate(self.transform.at(&cx.points, &cx.time, cx.time.current).rotation, velocity);
        let by = step(velocity, self.direction_only, cx.time.previous_dt, self.scale);
        for i in new {
            let previous = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::sub(previous, by));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 14DEC0 to 14DF00: the frame before and the scale.
    #[test]
    fn a_velocity_becomes_the_way_of_one_frame() {
        assert_eq!(step([8.0, -4.0, 2.0], false, 0.25, 3.0), [6.0, -3.0, 1.5]);
    }

    // 14DEB5: the length goes before the frame and the scale.
    #[test]
    fn a_direction_has_length_one() {
        assert_eq!(step([0.0, 0.0, -20.0], true, 0.5, 4.0), [0.0, 0.0, -2.0]);
    }

    #[test]
    fn no_velocity_has_no_direction() {
        assert_eq!(step([0.0; 3], true, 0.5, 4.0), [0.0; 3]);
    }
}
