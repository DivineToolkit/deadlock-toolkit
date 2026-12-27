// Gives every particle the velocity of a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RemapCPVelocityToVector", list: List::Operators, engine: &[0x200CA0], notes: &[], build };

struct Remap {
    point: usize,
    field: Attribute,
    scale: f32,
    normalize: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = usize::try_from(b.int("m_nControlPoint")?).unwrap_or(usize::MAX);
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let scale = b.float("m_flScale")?;
    let normalize = b.bool("m_bNormalize")?;
    Ok(Built::operator(Remap { point, field, scale, normalize }))
}

impl Remap {
    fn velocity(&self, way: Vec3, dt: f32) -> Vec3 {
        if self.normalize {
            math::scale(math::unit(way), self.scale)
        } else {
            math::scale(way, self.scale / dt.max(1e-20))
        }
    }
}

impl Operator for Remap {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let way = math::sub(cx.points.get(self.point).position, cx.points.previous(self.point).position);
        let velocity = self.velocity(way, cx.time.previous_dt);
        for i in 0..cx.particles.lanes() {
            cx.particles.set_vector(self.field, i, velocity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 200CA0
    #[test]
    fn a_speed_or_a_direction() {
        let mut remap = Remap { point: 0, field: Attribute::NORMAL, scale: 2.0, normalize: false };
        assert_eq!(remap.velocity([0.0, 3.0, 4.0], 0.5), [0.0, 12.0, 16.0]);
        remap.normalize = true;
        assert_eq!(remap.velocity([0.0, 0.0, -4.0], 0.5), [0.0, 0.0, -2.0]);
        assert_eq!(remap.velocity([0.0; 3], 0.5), [0.0; 3]);
    }
}
