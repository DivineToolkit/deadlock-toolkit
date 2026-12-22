// Gives new particles the speed of a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_InheritVelocity", list: List::Initializers, engine: &[0x14D960], notes: &[], build };

struct InheritVelocity {
    point: usize,
    scale: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    let scale = b.float("m_flVelocityScale")?;
    Ok(Built::initializer(InheritVelocity { point, scale }))
}

/// How far the point goes in a step as long as the last one; a jump of 100 or more is not taken over.
fn carried(now: Vec3, before: Vec3, time: Time) -> Option<Vec3> {
    let per_step = 1.0 / time.dt;
    let v: Vec3 = std::array::from_fn(|k| ((now[k] - before[k]) * time.previous_dt) * per_step);
    (((v[2] * v[2] + v[1] * v[1]) + v[0] * v[0]).sqrt() < 100.0).then_some(v)
}

impl Initializer for InheritVelocity {
    type State = ();

    fn access(&self) -> Access {
        let previous = Attribute::PREVIOUS_POSITION.set();
        Access { reads: previous, writes: previous, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        if cx.time.dt <= 0.0 {
            return;
        }
        let Some(v) = carried(cx.points.get(self.point).position, cx.points.previous(self.point).position, cx.time) else { return };
        let v = math::scale(v, self.scale);
        for i in new {
            let previous = math::sub(cx.particles.vector(Attribute::PREVIOUS_POSITION, i), v);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, previous);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(dt: f32, previous_dt: f32) -> Time {
        Time { dt, previous_dt, ..Time::default() }
    }

    // 14D9B6 to 14DA5E
    #[test]
    fn the_move_is_counted_in_the_last_step() {
        assert_eq!(carried([3.0, 2.0, 1.0], [1.0, 2.0, 2.0], time(0.5, 0.5)), Some([2.0, 0.0, -1.0]));
        assert_eq!(carried([3.0, 2.0, 1.0], [1.0, 2.0, 2.0], time(0.5, 0.25)), Some([1.0, 0.0, -0.5]));
        assert_eq!(carried([1.0, 0.0, 0.0], [0.0; 3], time(0.25, 1.0)), Some([4.0, 0.0, 0.0]));
    }

    // 14DA9E: the length must be under 100.
    #[test]
    fn a_jump_is_left_out() {
        assert_eq!(carried([60.0, 80.0, 0.0], [0.0; 3], time(0.5, 0.5)), None);
        assert_eq!(carried([60.0, 79.0, 0.0], [0.0; 3], time(0.5, 0.5)), Some([60.0, 79.0, 0.0]));
        assert_eq!(carried([f32::NAN; 3], [0.0; 3], time(0.5, 0.5)), None);
    }
}
