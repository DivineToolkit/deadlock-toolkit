// Puts a vector of every particle, taken as a place on a control point, where that point has it now.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_MovementRigidAttachToCP", list: List::Operators, engine: &[0x1E54C0, 0x1E55C0], notes: &[], build };

struct Attach {
    point: usize,
    /// The point and the number of its place that scale it all; `None` for one that has no such number, which is 0.
    scale: Option<(usize, Option<usize>)>,
    from: Attribute,
    to: Attribute,
    local: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let [from, to] = ["m_nFieldInput", "m_nFieldOutput"].map(|field| match b.attribute(field) {
        Ok(a) if a.kind() != AttributeKind::Vector => Err(BuildError(Reason::Field { field: format!("{field} = {a}") })),
        a => a,
    });
    let (scale, field) = (b.int("m_nScaleControlPoint")?.min(63), b.int("m_nScaleCPField")?);
    Ok(Built::operator(Attach {
        point: b.int("m_nControlPointNumber")?.clamp(0, 63) as usize,
        scale: usize::try_from(scale).ok().map(|point| (point, usize::try_from(field).ok().filter(|f| *f < 3))),
        from: from?,
        to: to?,
        local: b.bool("m_bOffsetLocal")?,
    }))
}

impl Attach {
    /// The sums in the engine's order.
    fn place(&self, point: &ControlPoint, scale: f32, v: Vec3) -> Vec3 {
        let [x, y, z] = v.map(|c| c * scale);
        std::array::from_fn(|k| {
            if self.local {
                ((x * point.forward[k] + y * point.left[k]) + point.up[k] * z) + point.position[k]
            } else {
                [x, y, z][k] + point.position[k]
            }
        })
    }
}

impl Operator for Attach {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: self.from.set(), writes: self.to.set(), ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let point = cx.points.get(self.point);
        let scale = self.scale.map_or(1.0, |(scale, field)| field.map_or(0.0, |f| cx.points.get(scale).position[f]));
        for i in 0..cx.particles.lanes() {
            let v = self.place(&point, scale, cx.particles.vector(self.from, i));
            cx.particles.set_vector(self.to, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1E55C0
    #[test]
    fn a_place_turns_with_the_point() {
        // Forward is +Y and left is -X.
        let point = ControlPoint { position: [10.0, 20.0, 30.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
        let of = |local| Attach { point: 0, scale: None, from: Attribute::PREVIOUS_POSITION, to: Attribute::POSITION, local };
        assert_eq!(of(true).place(&point, 1.0, [1.0, 2.0, 3.0]), [8.0, 21.0, 33.0]);
        assert_eq!(of(true).place(&point, 2.0, [1.0, 2.0, 3.0]), [6.0, 22.0, 36.0]);
        assert_eq!(of(false).place(&point, 2.0, [1.0, 2.0, 3.0]), [12.0, 24.0, 36.0]);
    }
}
