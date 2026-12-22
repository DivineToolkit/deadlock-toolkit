// Sets one vector of every particle to what an expression of two vectors gives.
use s2_particle_sim::expression;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_SetVectorAttributeToVectorExpression",
    list: List::Operators,
    engine: &[0x208EE0],
    notes: &[Note::Rounding("the game divides and takes unit length with the processor's approximate instructions")],
    build,
};

struct Set {
    expression: i64,
    a: VectorValue,
    b: VectorValue,
    lerp: FloatValue,
    field: Attribute,
    method: i64,
    unit_length: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let expression = b.choice_or("m_nExpression", 0)?;
    let first = b.vector_input_or("m_vInput1", [0.0; 3])?;
    let second = b.vector_input_or("m_vInput2", [0.0; 3])?;
    let lerp = b.float_input_or("m_flLerp", 0.0)?;
    let field = b.attribute_or("m_nOutputField", Attribute::NORMAL)?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nOutputField = {field}") }));
    }
    let method = b.choice_or("m_nSetMethod", 0)?;
    let unit_length = b.bool_or("m_bNormalizedOutput", false)?;
    Ok(Built::operator(Set { expression, a: first, b: second, lerp, field, method, unit_length }))
}

impl Set {
    /// The strength, then the set method, then the field's limits, then the length.
    #[expect(clippy::too_many_arguments, reason = "the values of one particle")]
    fn result(&self, a: Vec3, b: Vec3, t: f32, current: Vec3, initial: Vec3, dt: f32, strength: f32, r: Reciprocal) -> Vec3 {
        let value = expression::vector(self.expression, a, b, math::saturate(t), |a, b| expression::quotient(a, b, r));
        let value = value.map_or([0.0; 3], |v| math::scale(v, strength));
        let value = std::array::from_fn(|k| expression::set_method(self.method, current[k], initial[k], value[k], dt));
        let value = expression::limit_vector(self.field, value);
        if self.unit_length {
            expression::unit_in_group(value, r)
        } else {
            value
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
        let lerp = self.lerp.reader(cx);
        for i in 0..count {
            let (first, second) = (a.at(cx, i), b.at(cx, i));
            let initial = if matches!(self.method, 1 | 2) { cx.particles.initial_vector(self.field, i) } else { [0.0; 3] };
            let current = cx.particles.vector(self.field, i);
            let v = self.result(first, second, lerp.at(cx, i), current, initial, cx.time.dt, strength, cx.reciprocal);
            cx.particles.set_vector(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Vec3 = [1.0, -2.0, 3.0];
    const B: Vec3 = [4.0, 0.5, 0.0];

    fn set(expression: i64, method: i64, unit_length: bool, field: Attribute) -> Set {
        Set { expression, a: A.into(), b: B.into(), lerp: 0.0.into(), field, method, unit_length }
    }

    fn run(expression: i64, t: f32, strength: f32) -> Vec3 {
        let s = set(expression, 0, false, Attribute::NORMAL);
        s.result(A, B, t, [0.0; 3], [0.0; 3], 0.0, strength, Reciprocal::Exact)
    }

    // The engine's own results for these vectors.
    #[test]
    fn each_expression() {
        assert_eq!(run(0, 0.0, 0.5), [2.5, -0.75, 1.5]);
        assert_eq!(run(3, 0.0, 1.0), [0.25, -4.0, 25_165_824.0]);
        assert_eq!(run(7, 0.0, 1.0), [-1.5, 12.0, 8.5]);
        // The lerp stays between 0 and 1.
        assert_eq!(run(8, 1.5, 1.0), B);
        assert_eq!(run(-1, 0.0, 1.0), [0.0; 3]);
    }

    #[test]
    fn a_set_method_takes_the_scaled_result() {
        let s = set(4, 2, false, Attribute::NORMAL);
        let got = s.result(A, B, 0.0, [9.0; 3], [1.0, 2.0, 2.0], 0.0, 0.5, Reciprocal::Exact);
        assert_eq!(got, [1.5, 1.0, 3.5]);
    }

    #[test]
    fn a_colour_is_limited_and_the_length_comes_last() {
        let s = set(1, 0, false, Attribute::TINT);
        assert_eq!(s.result(A, B, 0.0, [0.0; 3], [0.0; 3], 0.0, 1.0, Reciprocal::Exact), [0.0, 0.0, 1.0]);
        let s = set(4, 0, true, Attribute::NORMAL);
        let run = |v| s.result(v, B, 0.0, [0.0; 3], [0.0; 3], 0.0, 1.0, Reciprocal::Exact);
        assert_eq!(run([0.0, 0.0, -4.0]), [0.0, 0.0, -1.0]);
        assert_eq!(run([0.0; 3]), [0.0; 3]);
    }
}
