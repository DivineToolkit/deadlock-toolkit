// Sets one vector of each new particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_InitVec",
    list: List::Initializers,
    engine: &[0x173520, 0x173D30],
    notes: &[Note::Rounding("in groups of four the game makes vectors unit length with the processor's approximate root")],
    build,
};

struct InitVec {
    value: VectorValue,
    field: Attribute,
    method: Method,
    unit: bool,
    previous: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Method {
    Replace,
    Multiply,
    Add,
    Ramp,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let value = b.vector_input_or("m_InputValue", [0.0; 3])?;
    let field = b.attribute_or("m_nOutputField", Attribute::TINT)?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nOutputField = {field}") }));
    }
    let method = match b.choice_or("m_nSetMethod", 0)? {
        1 | 4 => Method::Multiply,
        2 | 5 => Method::Add,
        3 => Method::Ramp,
        _ => Method::Replace,
    };
    let unit = b.bool_or("m_bNormalizedOutput", false)?;
    let previous = b.bool_or("m_bWritePreviousPosition", false)? && field == Attribute::POSITION;
    Ok(Built::initializer(InitVec { value, field, method, unit, previous }))
}

impl InitVec {
    fn combined(&self, value: Vec3, current: Vec3, dt: f32) -> Vec3 {
        match self.method {
            Method::Replace => value,
            Method::Multiply => math::mul(current, value),
            Method::Add => math::add(current, value),
            Method::Ramp => math::add(math::scale(value, dt), current),
        }
    }

    fn set(&self, cx: &mut StepCx, i: usize, value: Vec3, unit: impl Fn(Vec3) -> Vec3) {
        let mut out = self.combined(value, cx.particles.vector(self.field, i), cx.time.dt);
        if self.unit {
            out = unit(out);
        }
        cx.particles.set_vector(self.field, i, out);
        if self.previous {
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, out);
        }
    }
}

/// One step of the root's refinement and no guard: no length gives no number (`173FF4`).
fn unit_in_group([x, y, z]: Vec3, r: Reciprocal) -> Vec3 {
    let root = r.refined_root(z * z + (y * y + x * x));
    [x * root, y * root, z * root]
}

impl Initializer for InitVec {
    type State = ();

    fn access(&self) -> Access {
        let mut writes = self.field.set();
        if self.previous {
            writes |= Attribute::PREVIOUS_POSITION.set();
        }
        Access { writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let mut value = self.value.reader(cx);
        for i in new {
            let v = value.at(cx, i);
            self.set(cx, i, v, math::unit);
        }
    }

    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        let mut value = self.value.reader(cx);
        let r = cx.reciprocal;
        for i in groups.start * 4..groups.end * 4 {
            let v = value.at(cx, i);
            self.set(cx, i, v, |v| unit_in_group(v, r));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1738C7, 173FF4
    #[test]
    fn only_the_form_for_one_guards_against_no_length() {
        assert_eq!(math::unit([0.0; 3]), [0.0; 3]);
        assert!(unit_in_group([0.0; 3], Reciprocal::Exact).iter().all(|v| v.is_nan()));
        // One refinement leaves the last bit open, as the engine's does.
        for r in [Reciprocal::Exact, Reciprocal::Approximate] {
            assert!(unit_in_group([0.0, 3.0, 4.0], r).iter().zip([0.0, 0.6, 0.8]).all(|(a, b)| (a - b).abs() < 1e-6));
        }
    }
}
