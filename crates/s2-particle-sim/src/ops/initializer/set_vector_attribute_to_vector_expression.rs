// Sets one vector of each new particle to what an expression of two vectors gives. The two forms differ in how they
// divide, limit the lerp, take unit length and treat no expression.
use s2_particle_sim::expression;
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::value::{FloatReader, Span};

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_SetVectorAttributeToVectorExpression",
    list: List::Initializers,
    engine: &[0x16ACD0, 0x16BDC0],
    notes: &[Note::Rounding("the game takes roots and reciprocals with the processor's approximate instructions")],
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
    Ok(Built::initializer(Set { expression, a: first, b: second, lerp, field, method, unit_length }))
}

impl Set {
    /// At birth the value now is the initial one too.
    fn finish(&self, value: Vec3, current: Vec3, dt: f32) -> Vec3 {
        let value = std::array::from_fn(|k| expression::set_method(self.method, current[k], current[k], value[k], dt));
        expression::limit_vector(self.field, value)
    }

    fn one(&self, a: Vec3, b: Vec3, t: f32, current: Vec3, dt: f32, r: Reciprocal) -> Vec3 {
        let value = expression::vector(self.expression, a, b, t, |a, b| a / b).unwrap_or(current);
        let value = self.finish(value, current, dt);
        if !self.unit_length {
            return value;
        }
        let [x, y, z] = value;
        let square = ((x * x + f32::EPSILON) + y * y) + z * z;
        let root = r.root(square);
        math::scale(value, (3.0 - (root * square) * root) * (root * 0.5))
    }

    fn in_group(&self, a: Vec3, b: Vec3, t: f32, current: Vec3, dt: f32, r: Reciprocal) -> Vec3 {
        let value = expression::vector(self.expression, a, b, math::saturate(t), |a, b| expression::quotient(a, b, r));
        let value = self.finish(value.unwrap_or([0.0; 3]), current, dt);
        if self.unit_length {
            expression::unit_in_group(value, r)
        } else {
            value
        }
    }
}

/// Both forms set the lerp up for every particle there is and read it from particle 0 on, not from the first new one.
fn lerp_of_all<'v>(lerp: &'v FloatValue, cx: &mut StepCx) -> FloatReader<'v> {
    let span = cx.span;
    cx.span = Span { end: usize::MAX, ..span };
    let reader = lerp.reader_from_zero(cx);
    cx.span = span;
    reader
}

impl Initializer for Set {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let mut a = self.a.reader(cx);
        let mut b = self.b.reader(cx);
        let lerp = lerp_of_all(&self.lerp, cx);
        for i in new {
            let (first, second) = (a.at(cx, i), b.at(cx, i));
            let current = cx.particles.vector(self.field, i);
            let v = self.one(first, second, lerp.at(cx, i), current, cx.time.dt, cx.reciprocal);
            cx.particles.set_vector(self.field, i, v);
        }
    }

    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        let mut a = self.a.reader(cx);
        let mut b = self.b.reader(cx);
        let lerp = lerp_of_all(&self.lerp, cx);
        for i in groups.start * 4..groups.end * 4 {
            let (first, second) = (a.at(cx, i), b.at(cx, i));
            let current = cx.particles.vector(self.field, i);
            let v = self.in_group(first, second, lerp.at(cx, i), current, cx.time.dt, cx.reciprocal);
            cx.particles.set_vector(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Vec3 = [1.0, -2.0, 3.0];
    const B: Vec3 = [4.0, 0.5, 0.0];

    fn set(expression: i64, unit_length: bool, field: Attribute) -> Set {
        Set { expression, a: A.into(), b: B.into(), lerp: 0.0.into(), field, method: 0, unit_length }
    }

    // The engine's own results for these vectors.
    #[test]
    fn the_two_forms_differ() {
        let run = |e, t| {
            let s = set(e, false, Attribute::NORMAL);
            let r = Reciprocal::Exact;
            [s.one(A, B, t, [7.0; 3], 0.0, r), s.in_group(A, B, t, [7.0; 3], 0.0, r)]
        };
        assert_eq!(run(8, 1.5), [[5.5, 1.75, -1.5], [4.0, 0.5, 0.0]]);
        assert_eq!(run(3, 0.0), [[0.25, -4.0, f32::INFINITY], [0.25, -4.0, 25_165_824.0]]);
        assert_eq!(run(-1, 0.0), [[7.0; 3], [0.0; 3]]);
        assert_eq!(run(1, 0.0), [[-3.0, -2.5, 3.0]; 2]);
    }

    #[test]
    fn a_colour_is_limited_before_the_length() {
        let s = set(1, true, Attribute::TINT);
        let got = s.one(A, B, 0.0, [0.0; 3], 0.0, Reciprocal::Exact);
        assert!(got[0] == 0.0 && got[1] == 0.0 && (got[2] - 1.0).abs() < 1e-6, "{got:?}");
        let none = set(4, true, Attribute::NORMAL);
        assert_eq!(none.one([0.0; 3], B, 0.0, [0.0; 3], 0.0, Reciprocal::Exact), [0.0; 3]);
    }
}
