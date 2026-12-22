// Puts a control point at what an expression of two vectors gives. The strength only switches it on.
use s2_particle_sim::expression;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetControlPointToVectorExpression", list: List::PreEmission, engine: &[0x27E6C0, 0x360E0], notes: &[], build };

struct Set {
    expression: i64,
    point: Option<usize>,
    a: VectorValue,
    b: VectorValue,
    lerp: FloatValue,
    unit_length: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Set {
        expression: b.choice_or("m_nExpression", 0)?,
        point: usize::try_from(b.int_or("m_nOutputCP", 2)?).ok(),
        a: b.vector_input_or("m_vInput1", [0.0; 3])?,
        b: b.vector_input_or("m_vInput2", [0.0; 3])?,
        lerp: b.float_input_or("m_flLerp", 0.0)?,
        unit_length: b.bool_or("m_bNormalizedOutput", false)?,
    }))
}

impl Set {
    fn result(&self, a: Vec3, b: Vec3, t: f32) -> Vec3 {
        // No guard when dividing, and the lerp is not limited.
        let out = expression::vector(self.expression, a, b, t, |a, b| a / b).unwrap_or([0.0; 3]);
        if self.unit_length {
            unit(out)
        } else {
            out
        }
    }
}

// z first, as the engine adds the squares up.
fn unit([x, y, z]: Vec3) -> Vec3 {
    let length = ((z * z + y * y) + x * x).sqrt();
    if length == 0.0 || length < 1e-17 || length > 1e17 {
        // None stays none; the far ends are taken in double precision (`366F50`).
        return math::unit([x, y, z]);
    }
    math::scale([x, y, z], 1.0 / length)
}

impl Operator for Set {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        // The lerp comes first, set up as if for all particles; only the first value is used.
        let t = if cx.particles.is_empty() { self.lerp.collection(cx) } else { self.lerp.reader(cx).at(cx, 0) };
        let a = self.a.collection(cx);
        let b = self.b.collection(cx);
        let Some(point) = self.point else { return };
        cx.place_point(point, self.result(a, b, t));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Vec3 = [1.0, -2.0, 3.0];
    const B: Vec3 = [4.0, 0.5, 0.0];

    fn set(expression: i64, unit_length: bool) -> Set {
        Set { expression, point: Some(2), a: A.into(), b: B.into(), lerp: 0.0.into(), unit_length }
    }

    // The engine's own results for these inputs.
    #[test]
    fn each_expression() {
        let run = |e| set(e, false).result(A, B, 1.5);
        assert_eq!(run(0), [5.0, -1.5, 3.0]);
        assert_eq!(run(1), [-3.0, -2.5, 3.0]);
        assert_eq!(run(2), [4.0, -1.0, 0.0]);
        assert_eq!(run(3), [0.25, -4.0, f32::INFINITY]);
        assert_eq!(run(4), A);
        assert_eq!(run(5), [1.0, -2.0, 0.0]);
        assert_eq!(run(6), [4.0, 0.5, 3.0]);
        assert_eq!(run(7), [-1.5, 12.0, 8.5]);
        assert_eq!(run(8), [5.5, 1.75, -1.5]);
        assert_eq!(run(-1), [0.0; 3]);
    }

    #[test]
    fn normalized_after_the_expression() {
        let got = set(0, true).result(A, B, 0.0);
        assert!(got.iter().zip([0.830_455, -0.249_136, 0.498_273]).all(|(a, b)| (a - b).abs() < 1e-6), "{got:?}");
        assert_eq!(set(1, true).result(A, A, 0.0), [0.0; 3]);
        // Too short for single precision.
        assert_eq!(set(4, true).result([0.0, 1e-20, 0.0], B, 0.0), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn zero_by_zero_is_no_number() {
        assert!(set(3, false).result([0.0; 3], [0.0; 3], 0.0).iter().all(|v| v.is_nan()));
    }
}
