// Holds back the movement of particles near a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_DampenToCP",
    list: List::Operators,
    engine: &[0x1E2AA0],
    notes: &[Note::Rounding("the game takes the power with its own runtime's function")],
    build,
};

struct Dampen {
    point: usize,
    range: f32,
    exponent: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Dampen { point: b.int("m_nControlPointNumber")?.max(0) as usize, range: b.float("m_flRange")?, exponent: b.float("m_flScale")? }))
}

impl Dampen {
    /// Where a particle goes instead of `position`; `None` out of range of the point at `center`.
    fn held(&self, position: Vec3, previous: Vec3, center: Vec3, strength: f32) -> Option<Vec3> {
        let d = math::sub(position, center);
        let distance = ((d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]).sqrt();
        // What is no number passes too, as the engine's comparison lets it.
        if distance > self.range {
            return None;
        }
        // The part of the last movement that stays.
        let kept = (distance / self.range).powf(self.exponent);
        Some(std::array::from_fn(|k| (((position[k] - previous[k]) * kept + previous[k]) - position[k]) * strength + position[k]))
    }
}

impl Operator for Dampen {
    type State = ();

    fn access(&self) -> Access {
        // The engine also lists the lifetime, creation time and id (1C8970), so the system keeps ids.
        let moved = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        let listed = Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set() | Attribute::ID.set();
        Access { reads: moved | listed, writes: moved, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        if self.range.is_nan() || self.range <= 0.0 {
            return;
        }
        // Where the point is now, not where it was at the particle's time.
        let center = cx.points.get(self.point).position;
        for i in 0..cx.particles.lanes() {
            let position = cx.particles.vector(Attribute::POSITION, i);
            if let Some(v) = self.held(position, cx.particles.vector(Attribute::PREVIOUS_POSITION, i), center, strength) {
                cx.particles.set_vector(Attribute::POSITION, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(exponent: f32) -> Dampen {
        Dampen { point: 0, range: 10.0, exponent }
    }

    // 1E2C17 to 1E2C9E
    #[test]
    fn the_distance_over_the_range_is_the_part_of_the_movement_kept() {
        // Five from the point, half the range: half of the step of (4, 0, 0) stays.
        assert_eq!(op(1.0).held([5.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0; 3], 1.0), Some([3.0, 0.0, 0.0]));
        assert_eq!(op(2.0).held([5.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0; 3], 1.0), Some([2.0, 0.0, 0.0]));
        // Half the strength goes half of the way there.
        assert_eq!(op(2.0).held([5.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0; 3], 0.5), Some([3.5, 0.0, 0.0]));
    }

    // 1E2C14
    #[test]
    fn the_range_itself_is_inside() {
        assert_eq!(op(1.0).held([0.0, 10.0, 0.0], [0.0, 2.0, 0.0], [0.0; 3], 1.0), Some([0.0, 10.0, 0.0]));
        assert_eq!(op(1.0).held([0.0, 10.5, 0.0], [0.0, 2.0, 0.0], [0.0; 3], 1.0), None);
        // At the point itself nothing moves on.
        assert_eq!(op(1.0).held([1.0, 2.0, 3.0], [0.0; 3], [1.0, 2.0, 3.0], 1.0), Some([0.0; 3]));
    }

    // 1C8970
    #[test]
    fn it_lists_the_id_though_it_never_reads_it() {
        assert!(op(1.0).access().reads.contains(Attribute::ID));
    }
}
