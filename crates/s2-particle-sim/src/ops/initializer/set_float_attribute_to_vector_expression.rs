// Sets one number of each new particle to a number worked out of two vectors. Engine behaviour: in groups of four it runs
// over all living particles, and reads its inputs as many particles further on as there were before. No file of the game
// has it.
use s2_particle_sim::expression;
use s2_particle_sim::noise;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_SetFloatAttributeToVectorExpression",
    list: List::Initializers,
    engine: &[0x16DDF0, 0x16CF00],
    notes: &[Note::Unproven("in groups of four the game reads its inputs past their end, whatever is in memory there")],
    build,
};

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
    // In groups of four these two read a store that is not there, and the game crashes.
    b.expect("m_nSetMethod", !matches!(method, 1 | 2));
    Ok(Built::initializer(Set { expression, a: first, b: second, remap, field, method }))
}

impl Set {
    /// The limit comes before the remap here. Nothing to do keeps the value.
    fn result(&self, a: Vec3, b: Vec3, current: f32, dt: f32, noise: fn(Vec3) -> f32) -> f32 {
        let scale = if self.field.is_angle() && !matches!(self.method, 1 | 4) { f32::from_bits(0x3C8E_FA35) } else { 1.0 };
        let Some(value) = expression::number(self.expression, a, b, noise) else { return current };
        let value = expression::set_method(self.method, current, current, value * scale, dt);
        let value = match self.field {
            Attribute::ALPHA | Attribute::ALPHA2 => expression::limit(self.field, value),
            _ => value,
        };
        self.remap.apply(value)
    }

    fn set(&self, cx: &mut StepCx, i: usize, a: Vec3, b: Vec3, noise: fn(Vec3) -> f32) {
        let v = self.result(a, b, cx.particles.float(self.field, i), cx.time.dt, noise);
        cx.particles.set_float(self.field, i, v);
    }
}

impl Initializer for Set {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let mut a = self.a.reader(cx);
        let mut b = self.b.reader(cx);
        for i in new {
            let (first, second) = (a.at(cx, i), b.at(cx, i));
            self.set(cx, i, first, second, noise::value_of_one);
        }
    }

    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        let back = groups.start * 4;
        let mut a = self.a.reader(cx);
        let mut b = self.b.reader(cx);
        for i in 0..cx.particles.len() {
            let (first, second) = (a.at(cx, i + back), b.at(cx, i + back));
            self.set(cx, i, first, second, noise::value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The length of (1, 2, 2), which is 3, for a particle that has 10.
    fn run(method: i64, field: Attribute, times: f32) -> f32 {
        let zero = || VectorValue::from([0.0; 3]);
        let set = Set { expression: 3, a: zero(), b: zero(), remap: OutputRemap::times(times), field, method };
        set.result([1.0, 2.0, 2.0], [0.0; 3], 10.0, 0.1, noise::value)
    }

    // The engine's own results.
    #[test]
    fn the_limit_comes_before_the_remap() {
        assert_eq!(run(5, Attribute::RADIUS, 10.0), 130.0);
        assert!((run(3, Attribute::RADIUS, 10.0) - 103.0).abs() < 1e-4);
        assert_eq!(run(0, Attribute::ALPHA, 0.1), 0.1);
    }
}
