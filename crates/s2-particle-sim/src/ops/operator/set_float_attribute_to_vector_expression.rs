// Sets one number of every particle to a number worked out of two vectors.
use s2_particle_sim::expression;
use s2_particle_sim::noise;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetFloatAttributeToVectorExpression", list: List::Operators, engine: &[0x20A0B0, 0x36EAC0], notes: &[], build };

struct Set {
    expression: i64,
    a: VectorValue,
    b: VectorValue,
    remap: OutputRemap,
    field: Attribute,
    method: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let expression = b.choice_or("m_nExpression", 0)?;
    let first = b.vector_input_or("m_vInput1", [0.0; 3])?;
    let second = b.vector_input_or("m_vInput2", [0.0; 3])?;
    let remap = b.output_remap("m_flOutputRemap")?;
    let field = b.attribute_or("m_nOutputField", Attribute::RADIUS)?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nOutputField = {field}") }));
    }
    let method = b.choice_or("m_nSetMethod", 0)?;
    Ok(Built::operator(Set { expression, a: first, b: second, remap, field, method }))
}

impl Set {
    /// What the result is multiplied by: angles are given in degrees except when scaling.
    fn scale(&self, strength: f32) -> f32 {
        if self.field.is_angle() && !matches!(self.method, 1 | 4) {
            strength * f32::from_bits(0x3C8E_FA35)
        } else {
            strength
        }
    }

    /// The set method comes before the remap here, the other way round than for the scalar classes.
    fn result(&self, a: Vec3, b: Vec3, current: f32, initial: f32, dt: f32, strength: f32) -> f32 {
        let value = expression::number(self.expression, a, b, noise::value).map_or(0.0, |v| v * self.scale(strength));
        let value = self.remap.apply(expression::set_method(self.method, current, initial, value, dt));
        match self.field {
            Attribute::ALPHA | Attribute::ALPHA2 => expression::limit(self.field, value),
            _ => value,
        }
    }
}

impl Operator for Set {
    type State = ();

    fn access(&self) -> Access {
        let initial = if matches!(self.method, 1 | 2) { self.field.set() } else { AttributeSet::EMPTY };
        Access { writes: self.field.set(), initial, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let count = cx.particles.lanes();
        let mut a = self.a.reader(cx);
        let mut b = self.b.reader(cx);
        for i in 0..count {
            let (first, second) = (a.at(cx, i), b.at(cx, i));
            let initial = if matches!(self.method, 1 | 2) { cx.particles.initial_float(self.field, i) } else { 0.0 };
            let current = cx.particles.float(self.field, i);
            let v = self.result(first, second, current, initial, cx.time.dt, strength);
            cx.particles.set_float(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The length of (1, 2, 2), which is 3, for a particle that has 10.
    fn run(method: i64, field: Attribute, times: f32, current: f32, strength: f32) -> f32 {
        let zero = || VectorValue::from([0.0; 3]);
        let set = Set { expression: 3, a: zero(), b: zero(), remap: OutputRemap::times(times), field, method };
        set.result([1.0, 2.0, 2.0], [0.0; 3], current, 10.0, 0.1, strength)
    }

    // The engine's own results.
    #[test]
    fn the_set_method_comes_before_the_remap() {
        let radius = |m, current| run(m, Attribute::RADIUS, 10.0, current, 0.5);
        assert_eq!([radius(0, 10.0), radius(1, 10.0), radius(5, 10.0)], [15.0, 150.0, 115.0]);
        assert_eq!(radius(5, radius(5, 10.0)), 1165.0);
    }

    #[test]
    fn angles_are_given_in_degrees_except_when_scaling() {
        let roll = |m| run(m, Attribute::ROTATION, 1.0, 10.0, 1.0);
        assert!((roll(0) - 0.052_359_88).abs() < 1e-8 && (roll(2) - 10.052_36).abs() < 1e-5);
        assert_eq!(roll(1), 30.0);
        assert_eq!(run(0, Attribute::ALPHA, 1.0, 0.0, 1.0), 1.0);
    }
}
