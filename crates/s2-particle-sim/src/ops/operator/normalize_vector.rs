// Gives a vector of every particle one length.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_NormalizeVector",
    list: List::Operators,
    engine: &[0x201C60, 0x1C9640],
    notes: &[Note::Rounding("the game takes the inverse root with the processor's approximate instruction")],
    build,
};

struct Normalize {
    field: Attribute,
    scale: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(Normalize { field, scale: b.float("m_flScale")? }))
}

impl Normalize {
    /// Only the third part is moved off zero, and it stays moved.
    fn result(&self, v: Vec3, r: Reciprocal) -> Vec3 {
        let [x, y, z] = [v[0] + 0.0, v[1] + 0.0, v[2] + f32::EPSILON];
        let n = r.refined_root(z * z + (y * y + x * x));
        [x, y, z].map(|c| c * n * self.scale)
    }
}

impl Operator for Normalize {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: self.field.set(), writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        for i in 0..cx.particles.lanes() {
            let v = self.result(cx.particles.vector(self.field, i), cx.reciprocal);
            cx.particles.set_vector(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op() -> Normalize {
        Normalize { field: Attribute::NORMAL, scale: 10.0 }
    }

    // 180201CF0
    #[test]
    fn the_length_is_the_scale() {
        let [x, y, z] = op().result([3.0, 4.0, 0.0], Reciprocal::Exact);
        assert!((x - 6.0).abs() < 1e-5 && (y - 8.0).abs() < 1e-5 && z < 1e-5);
    }

    #[test]
    fn nothing_points_along_the_third_axis() {
        let [x, y, z] = op().result([0.0; 3], Reciprocal::Exact);
        assert_eq!([x, y], [0.0; 2]);
        assert!((z - 10.0).abs() < 1e-5);
    }

    #[test]
    fn a_negative_part_keeps_its_side() {
        assert!((op().result([0.0, -2.0, 0.0], Reciprocal::Exact)[1] + 10.0).abs() < 1e-5);
    }
}
