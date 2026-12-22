// Keeps a value between two inputs.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_ClampScalar", list: List::Operators, engine: &[0x1C9660], notes: &[], build };

struct Clamp {
    field: Attribute,
    min: FloatValue,
    max: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let min = b.float_input("m_flOutputMin")?;
    let max = b.float_input("m_flOutputMax")?;
    Ok(Built::operator(Clamp { field, min, max }))
}

/// The lower bound first, so the upper one wins when they cross; then blended by the strength.
fn clamp(value: f32, min: f32, max: f32, strength: f32) -> f32 {
    let raised = if min > value { min } else { value };
    let kept = if max < raised { max } else { raised };
    if strength >= 1.0 {
        kept
    } else {
        kept * strength + value * (1.0 - strength)
    }
}

impl Operator for Clamp {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let count = cx.particles.len();
        let min = self.min.reader(cx, 0..count);
        let max = self.max.reader(cx, 0..count);
        for i in 0..count {
            let v = clamp(cx.particles.float(self.field, i), min.at(cx, i), max.at(cx, i), strength);
            cx.particles.set_float(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1C9660
    #[test]
    fn keeps_between_the_bounds() {
        assert_eq!([0.0, 2.0, 9.0].map(|v| clamp(v, 1.0, 3.0, 1.0)), [1.0, 2.0, 3.0]);
        assert_eq!(clamp(9.0, 1.0, 3.0, 0.25), 7.5);
    }

    #[test]
    fn the_upper_bound_wins_over_the_lower() {
        assert_eq!([0.0, 4.0, 9.0].map(|v| clamp(v, 5.0, 3.0, 1.0)), [3.0; 3]);
    }

    #[test]
    fn what_is_no_number_is_kept() {
        assert!(clamp(f32::NAN, 1.0, 3.0, 1.0).is_nan());
    }
}
