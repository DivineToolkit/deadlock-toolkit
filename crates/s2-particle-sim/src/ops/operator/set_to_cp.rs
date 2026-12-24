// Puts every particle at one place by a control point, without speed.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SetToCP", list: List::Operators, engine: &[0x1E2DF0, 0x1E2A80, 0x3730D0, 0x367140], notes: &[], build };

struct ToPoint {
    point: usize,
    offset: Vec3,
    /// Whether the offset is on the point's own axes.
    local: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(ToPoint {
        point: b.int("m_nControlPointNumber")?.clamp(0, 63) as usize,
        offset: b.vector("m_vecOffset")?,
        local: b.bool("m_bOffsetLocal")?,
    }))
}

impl ToPoint {
    /// The sums in the engine's order.
    fn place(&self, point: &ControlPoint) -> Vec3 {
        let [x, y, z] = self.offset;
        std::array::from_fn(|k| {
            if self.local {
                (point.left[k] * y + point.position[k]) + (point.forward[k] * x + point.up[k] * z)
            } else {
                self.offset[k] + point.position[k]
            }
        })
    }
}

impl Operator for ToPoint {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let place = self.place(&cx.points.get(self.point));
        for i in 0..cx.particles.lanes() {
            cx.particles.set_vector(Attribute::POSITION, i, place);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Forward is +Y and left is -X.
    fn turned() -> ControlPoint {
        ControlPoint { position: [10.0, 20.0, 30.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }
    }

    fn op(local: bool) -> ToPoint {
        ToPoint { point: 0, offset: [1.0, 2.0, 3.0], local }
    }

    // 1E2F29: in the world the offset is added.
    #[test]
    fn the_offset_is_added() {
        assert_eq!(op(false).place(&turned()), [11.0, 22.0, 33.0]);
    }

    // 1E2E68: on the axes, forward takes the first number, left the second, up the third.
    #[test]
    fn a_local_offset_turns_with_the_point() {
        assert_eq!(op(true).place(&turned()), [8.0, 21.0, 33.0]);
    }

    #[test]
    fn an_unturned_point_gives_the_same_both_ways() {
        let point = ControlPoint::at([1.0, -1.0, 0.5]);
        assert_eq!(op(true).place(&point), op(false).place(&point));
    }
}
