// Sets one vector of every particle from an input.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_SetVec",
    list: List::Operators,
    engine: &[0x2122C0, 0x20AFC0],
    notes: &[Note::Rounding("the game makes vectors unit length with the processor's approximate root")],
    build,
};

struct SetVec {
    value: VectorValue,
    lerp: FloatValue,
    field: Attribute,
    method: i64,
    unit_length: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let value = b.vector_input("m_InputValue")?;
    let lerp = b.float_input_or("m_Lerp", 1.0)?;
    let field = b.attribute("m_nOutputField")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nOutputField = {field}") }));
    }
    let method = b.choice("m_nSetMethod")?;
    let unit_length = b.bool_or("m_bNormalizedOutput", false)?;
    Ok(Built::operator(SetVec { value, lerp, field, method, unit_length }))
}

impl SetVec {
    /// The new value; `None` for a method the engine does not have.
    fn result(&self, input: Vec3, t: f32, current: Vec3, initial: Vec3, dt: f32, r: Reciprocal) -> Option<Vec3> {
        let target: Vec3 = match self.method {
            0 => input,
            1 => std::array::from_fn(|k| input[k] * initial[k]),
            2 => std::array::from_fn(|k| input[k] + initial[k]),
            3 => std::array::from_fn(|k| dt * input[k] + current[k]),
            4 => std::array::from_fn(|k| input[k] * current[k]),
            5 => std::array::from_fn(|k| current[k] + input[k]),
            _ => return None,
        };
        // Colours and glow are held between 0 and 1 before the mix, not after.
        let colour = matches!(self.field, Attribute::TINT | Attribute::ALPHA | Attribute::GLOW | Attribute::GLOW_ALPHA);
        let target = if colour { target.map(math::saturate) } else { target };
        let out: Vec3 = std::array::from_fn(|k| (target[k] - current[k]) * t + current[k]);
        if !self.unit_length {
            return Some(out);
        }
        let mut squared = out[2] * out[2] + (out[1] * out[1] + out[0] * out[0]);
        if squared.abs() < f32::MIN_POSITIVE {
            squared = f32::from_bits(squared.to_bits() | f32::EPSILON.to_bits());
        }
        let scale = r.root(squared);
        Some(out.map(|v| v * scale))
    }
}

impl Operator for SetVec {
    type State = ();

    fn access(&self) -> Access {
        let initial = if matches!(self.method, 1 | 2) { self.field.set() } else { AttributeSet::EMPTY };
        Access { writes: self.field.set(), initial, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let count = cx.particles.lanes();
        let mut value = self.value.reader(cx);
        let lerp = self.lerp.reader(cx);
        for i in 0..count {
            let input = value.at(cx, i);
            // The strength joins the lerp before the limit.
            let t = math::saturate(strength * lerp.at(cx, i));
            let initial = if matches!(self.method, 1 | 2) { cx.particles.initial_vector(self.field, i) } else { [0.0; 3] };
            let current = cx.particles.vector(self.field, i);
            if let Some(v) = self.result(input, t, current, initial, cx.time.dt, cx.reciprocal) {
                cx.particles.set_vector(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: Vec3 = [2.0, -1.0, 0.5];
    const CURRENT: Vec3 = [1.0, 2.0, 4.0];
    const INITIAL: Vec3 = [3.0, 5.0, 8.0];

    fn set(field: Attribute, method: i64, unit_length: bool) -> SetVec {
        SetVec { value: [0.0; 3].into(), lerp: 1.0.into(), field, method, unit_length }
    }

    // 2122C0
    #[test]
    fn each_method() {
        let run = |m| set(Attribute::POSITION, m, false).result(INPUT, 1.0, CURRENT, INITIAL, 0.25, Reciprocal::Exact);
        assert_eq!(run(0), Some(INPUT));
        assert_eq!(run(1), Some([6.0, -5.0, 4.0]));
        assert_eq!(run(2), Some([5.0, 4.0, 8.5]));
        assert_eq!(run(3), Some([1.5, 1.75, 4.125]));
        assert_eq!(run(4), Some([2.0, -2.0, 2.0]));
        assert_eq!(run(5), Some([3.0, 1.0, 4.5]));
        assert_eq!(run(6), None);
    }

    #[test]
    fn a_colour_is_limited_before_the_mix() {
        // The target 2, -1, 0.5 becomes 1, 0, 0.5; halfway from 1, 2, 4.
        assert_eq!(set(Attribute::TINT, 0, false).result(INPUT, 0.5, CURRENT, INITIAL, 0.0, Reciprocal::Exact), Some([1.0, 1.0, 2.25]));
    }

    #[test]
    fn unit_length_is_taken_after_the_mix() {
        let run = |r| set(Attribute::NORMAL, 0, true).result([1.0, 2.0, -4.0], 0.5, [1.0, 2.0, 4.0], INITIAL, 0.0, r);
        let root = 1.0 / 5.0_f32.sqrt();
        assert_eq!(run(Reciprocal::Exact), Some([root, 2.0 * root, 0.0]));
        let root = Reciprocal::Approximate.root(5.0);
        assert_eq!(run(Reciprocal::Approximate), Some([root, 2.0 * root, 0.0]));
    }

    #[test]
    fn a_vector_of_no_length_stays_one() {
        assert_eq!(set(Attribute::NORMAL, 0, true).result([0.0; 3], 1.0, CURRENT, INITIAL, 0.0, Reciprocal::Approximate), Some([0.0; 3]));
    }
}
