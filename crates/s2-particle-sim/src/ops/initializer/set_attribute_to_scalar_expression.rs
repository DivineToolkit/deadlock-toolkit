// Sets one number of each new particle to what an expression of two numbers gives. Engine behaviour: in groups of four it
// runs over all living particles, so a second burst of 16 or more changes the old ones again.
use s2_particle_sim::expression;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_SetAttributeToScalarExpression", list: List::Initializers, engine: &[0x168990, 0x169CF0], notes: &[], build };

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
    Ok(Built::initializer(Set { expression, a: first, b: second, remap, field, method }))
}

impl Set {
    /// `remainder` differs between the two forms. At birth the value now is the initial one too.
    fn result(&self, a: f32, b: f32, current: f32, dt: f32, remainder: fn(f32, f32) -> f32) -> f32 {
        let value = expression::scalar(self.expression, a, b, remainder).unwrap_or(current);
        let value = expression::set_method(self.method, current, current, self.remap.apply(value), dt);
        expression::limit(self.field, value)
    }

    fn set(&self, cx: &mut StepCx, i: usize, a: f32, b: f32, remainder: fn(f32, f32) -> f32) {
        let v = self.result(a, b, cx.particles.float(self.field, i), cx.time.dt, remainder);
        cx.particles.set_float(self.field, i, v);
    }
}

/// The form for one takes the C library's remainder.
fn library_rest(a: f32, b: f32) -> f32 {
    if b == 0.0 {
        a
    } else {
        a % b
    }
}

impl Initializer for Set {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let a = self.a.reader(cx);
        let b = self.b.reader(cx);
        for i in new {
            let (first, second) = (a.at(cx, i), b.at(cx, i));
            self.set(cx, i, first, second, library_rest);
        }
    }

    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        // Set up for every group from the first, whichever are new.
        let back = groups.start * 4;
        let a = self.a.reader_from_zero(cx);
        let b = self.b.reader_from_zero(cx);
        for i in 0..cx.particles.len() {
            let (first, second) = (a.at(cx, i + back), b.at(cx, i + back));
            self.set(cx, i, first, second, expression::rest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(expression: i64, method: i64, times: f32) -> Set {
        Set { expression, a: 0.0.into(), b: 0.0.into(), remap: OutputRemap::times(times), field: Attribute::RADIUS, method }
    }

    // The engine's own results for a particle that has 10.
    #[test]
    fn the_remap_comes_before_the_set_method() {
        let run = |m| set(4, m, 10.0).result(3.0, 0.0, 10.0, 0.1, library_rest);
        assert_eq!([run(0), run(5), run(1), run(3)], [30.0, 40.0, 300.0, 13.0]);
    }

    #[test]
    fn each_form_has_its_remainder() {
        let run = |a, b, f| set(7, 0, 1.0).result(a, b, 0.0, 0.0, f);
        assert_eq!([run(7.0, 2.0, library_rest), run(7.0, 2.0, expression::rest), run(7.0, 0.0, library_rest)], [1.0, 1.0, 7.0]);
        // Past a whole number of 32 bits the two part.
        assert_ne!(run(1e10, 3.0, library_rest), run(1e10, 3.0, expression::rest));
    }

    #[test]
    fn nothing_to_do_keeps_the_value() {
        assert_eq!(set(-1, 5, 1.0).result(3.0, 1.0, 10.0, 0.0, library_rest), 20.0);
    }
}
