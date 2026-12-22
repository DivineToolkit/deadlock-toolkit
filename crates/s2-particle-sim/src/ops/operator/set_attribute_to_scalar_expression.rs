// Sets one number of every particle to what an expression of two numbers gives.
use s2_particle_sim::expression;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SetAttributeToScalarExpression", list: List::Operators, engine: &[0x207DC0, 0x207D50], notes: &[], build };

struct Set {
    expression: i64,
    a: FloatValue,
    b: FloatValue,
    remap: OutputRemap,
    field: Attribute,
    method: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let expression = b.choice_or("m_nExpression", 0)?;
    let first = b.float_input_or("m_flInput1", 0.0)?;
    let second = b.float_input_or("m_flInput2", 0.0)?;
    let remap = b.output_remap("m_flOutputRemap")?;
    let field = b.attribute_or("m_nOutputField", Attribute::RADIUS)?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nOutputField = {field}") }));
    }
    let method = b.choice_or("m_nSetMethod", 0)?;
    Ok(Built::operator(Set { expression, a: first, b: second, remap, field, method }))
}

impl Set {
    /// The strength, then the remap, then the set method, then the field's limits.
    fn result(&self, a: f32, b: f32, current: f32, initial: f32, dt: f32, strength: f32) -> f32 {
        let value = match expression::scalar(self.expression, a, b, expression::rest) {
            Some(v) if expression::is_comparison(self.expression) => v,
            Some(v) => v * strength,
            None => current,
        };
        let value = expression::set_method(self.method, current, initial, self.remap.apply(value), dt);
        expression::limit(self.field, value)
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
        let a = self.a.reader(cx);
        let b = self.b.reader(cx);
        for i in 0..count {
            let initial = if matches!(self.method, 1 | 2) { cx.particles.initial_float(self.field, i) } else { 0.0 };
            let current = cx.particles.float(self.field, i);
            let v = self.result(a.at(cx, i), b.at(cx, i), current, initial, cx.time.dt, strength);
            cx.particles.set_float(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(expression: i64, method: i64, remap: OutputRemap, field: Attribute) -> Set {
        Set { expression, a: 0.0.into(), b: 0.0.into(), remap, field, method }
    }

    fn times_ten() -> OutputRemap {
        OutputRemap::times(10.0)
    }

    // The engine's own results, for -7 and 2 at half strength.
    #[test]
    fn each_expression() {
        let run = |e| set(e, 0, OutputRemap::default(), Attribute::SEQUENCE).result(-7.0, 2.0, 3.0, 0.0, 0.0, 0.5);
        assert_eq!([run(0), run(1), run(2), run(3), run(4), run(5), run(6)], [-2.5, -4.5, -7.0, -1.75, -3.5, -3.5, 1.0]);
        assert_eq!([run(7), run(8), run(9), run(10), run(-1)], [-0.5, 0.0, 0.0, 1.0, 3.0]);
    }

    #[test]
    fn the_remap_comes_before_the_set_method() {
        let run = |m, current| set(4, m, times_ten(), Attribute::RADIUS).result(3.0, 0.0, current, 10.0, 0.1, 0.5);
        assert_eq!(run(1, 3.0), 150.0);
        assert_eq!([run(3, 10.0), run(3, run(3, 10.0))], [11.5, 13.0]);
        assert_eq!(run(5, run(5, 10.0)), 40.0);
    }

    #[test]
    fn each_field_has_its_limits_and_angles_stay_as_they_are() {
        let run = |field| set(4, 0, OutputRemap::default(), field).result(-4.0, 0.0, 0.5, 0.0, 0.0, 1.0);
        assert_eq!([run(Attribute::ALPHA), run(Attribute::RADIUS), run(Attribute::ROTATION)], [0.0, 0.0, -4.0]);
    }
}
