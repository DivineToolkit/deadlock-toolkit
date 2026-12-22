// Sets one component of a control point to what an expression of two numbers gives. The strength only switches it on.
use s2_particle_sim::expression;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetControlPointFieldToScalarExpression", list: List::PreEmission, engine: &[0x27C260, 0x279700, 0x59730], notes: &[], build };

struct Set {
    expression: i64,
    a: FloatValue,
    b: FloatValue,
    remap: OutputRemap,
    point: Option<usize>,
    component: i32,
    interpolation: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Set {
        expression: b.choice_or("m_nExpression", 0)?,
        a: b.float_input_or("m_flInput1", 0.0)?,
        b: b.float_input_or("m_flInput2", 0.0)?,
        remap: b.output_remap("m_flOutputRemap")?,
        point: usize::try_from(b.int_or("m_nOutputCP", 2)?).ok(),
        component: b.int_or("m_nOutVectorField", 0)?,
        interpolation: b.float_input_or("m_flInterpolation", 1.0)?,
    }))
}

impl Set {
    /// The new component, from the one there now.
    fn result(&self, a: f32, b: f32, t: f32, old: f32) -> f32 {
        // The remainder is the C library's, with no guard.
        let r = self.remap.apply(expression::scalar(self.expression, a, b, |a, b| a % b).unwrap_or(0.0));
        if t == 1.0 {
            r
        } else {
            old + math::saturate(t) * (r - old)
        }
    }
}

impl Operator for Set {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let a = self.a.collection(cx);
        let b = self.b.collection(cx);
        let t = self.interpolation.collection(cx);
        let (Some(point), Ok(component)) = (self.point, usize::try_from(self.component)) else { return };
        let mut position = cx.points.get(point).position;
        let Some(c) = position.get_mut(component) else { return };
        *c = self.result(a, b, t, *c);
        cx.place_point(point, position);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(expression: i64) -> Set {
        let zero = || FloatValue::from(0.0);
        Set { expression, a: zero(), b: zero(), remap: OutputRemap::default(), point: Some(2), component: 0, interpolation: 1.0.into() }
    }

    // The engine's own results.
    #[test]
    fn each_expression() {
        let run = |e, a, b| set(e).result(a, b, 1.0, 3.0);
        assert_eq!([run(0, 7.0, 2.0), run(1, 7.0, 2.0), run(2, 7.0, 2.0), run(3, 7.0, 2.0)], [9.0, 5.0, 14.0, 3.5]);
        assert_eq!([run(3, 7.0, 0.0), run(4, 7.0, 2.0), run(5, 7.0, 2.0), run(6, 7.0, 2.0)], [0.0, 7.0, 2.0, 7.0]);
        assert_eq!([run(7, -7.0, 2.0), run(8, 2.0, 2.0), run(9, 7.0, 2.0), run(10, 7.0, 2.0)], [-1.0, 1.0, 1.0, 0.0]);
        assert_eq!(run(-1, 7.0, 2.0), 0.0);
        assert!(run(7, 7.0, 0.0).is_nan());
    }

    #[test]
    fn the_interpolation_goes_from_the_value_there_and_stays_in_range() {
        let run = |t, old| set(0).result(7.0, 2.0, t, old);
        assert_eq!([run(0.25, 3.0), run(0.25, 4.5), run(1.5, 3.0), run(-1.0, 3.0)], [4.5, 5.625, 9.0, 3.0]);
    }
}
