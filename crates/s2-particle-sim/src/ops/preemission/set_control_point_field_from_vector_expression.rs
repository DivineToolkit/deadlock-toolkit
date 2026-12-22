// Sets one component of a control point to a number worked out of two vectors.
use s2_particle_sim::expression;
use s2_particle_sim::noise;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetControlPointFieldFromVectorExpression", list: List::PreEmission, engine: &[0x27D870, 0x279700, 0x36E850], notes: &[], build };

struct Set {
    expression: i64,
    a: VectorValue,
    b: VectorValue,
    remap: OutputRemap,
    point: Option<usize>,
    component: i32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // Stored and never read.
    b.ignore(&["m_flLerp"]);
    Ok(Built::operator(Set {
        expression: b.choice_or("m_nExpression", 0)?,
        a: b.vector_input_or("m_vecInput1", [0.0; 3])?,
        b: b.vector_input_or("m_vecInput2", [0.0; 3])?,
        remap: b.output_remap("m_flOutputRemap")?,
        point: usize::try_from(b.int_or("m_nOutputCP", 2)?).ok(),
        component: b.int_or("m_nOutVectorField", 0)?,
    }))
}

impl Set {
    fn result(&self, a: Vec3, b: Vec3, strength: f32) -> f32 {
        // Unlike the other classes for control points, the strength scales the result.
        self.remap.apply(expression::number(self.expression, a, b, noise::value_of_one).map_or(0.0, |v| v * strength))
    }
}

impl Operator for Set {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let a = self.a.collection(cx);
        let b = self.b.collection(cx);
        let (Some(point), Ok(component)) = (self.point, usize::try_from(self.component)) else { return };
        let mut position = cx.points.get(point).position;
        let Some(c) = position.get_mut(component) else { return };
        *c = self.result(a, b, strength);
        cx.place_point(point, position);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Vec3 = [1.0, -2.0, 3.0];
    const B: Vec3 = [4.0, 0.5, 0.0];

    fn run(expression: i64, strength: f32) -> f32 {
        let set = Set { expression, a: A.into(), b: B.into(), remap: OutputRemap::default(), point: Some(2), component: 0 };
        set.result(A, B, strength)
    }

    // The engine's own results for these vectors.
    #[test]
    fn each_expression() {
        assert_eq!([run(0, 1.0), run(0, 0.5), run(2, 1.0), run(4, 1.0)], [3.0, 1.5, 24.25, 14.0]);
        assert!((run(1, 1.0) - 4.924_429).abs() < 1e-6 && (run(3, 1.0) - 3.741_657_5).abs() < 1e-6);
        assert!((run(5, 1.0) + 0.611_444).abs() < 1e-6, "{}", run(5, 1.0));
        assert_eq!(run(-1, 1.0), 0.0);
    }
}
