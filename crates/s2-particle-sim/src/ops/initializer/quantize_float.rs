// Rounds a number of each new particle to a whole number of steps.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_QuantizeFloat", list: List::Initializers, engine: &[0x1684C0, 0x167D70], notes: &[], build };

struct Quantize {
    step: FloatValue,
    field: Attribute,
    /// Radians for an angle's step, given in degrees.
    scale: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let step = b.float_input("m_InputValue")?;
    let field = b.attribute("m_nOutputField")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nOutputField = {field}") }));
    }
    let angle = matches!(field, Attribute::ROTATION | Attribute::YAW | Attribute::PITCH);
    let scale = if angle { f32::from_bits(0x3C8E_FA35) } else { 1.0 };
    Ok(Built::initializer(Quantize { step, field, scale }))
}

/// The nearest multiple of the step; a step of nothing changes nothing.
fn quantized(value: f32, step: f32) -> f32 {
    if !(step < 0.0 || 0.0 < step) {
        return value;
    }
    let x = value / step + 0.5;
    // The engine rounds down by way of 2^23.
    let big = if 0.0 <= x { 8_388_608.0 } else { -8_388_608.0 };
    let nearest = (x + big) - big;
    let down = if x < nearest { nearest - 1.0 } else { nearest };
    down * step
}

impl Initializer for Quantize {
    type State = ();

    fn access(&self) -> Access {
        let field = self.field.set();
        Access { writes: field, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let step = self.step.reader(cx);
        for i in new {
            let step = self.scale * step.at(cx, i);
            let value = quantized(cx.particles.float(self.field, i), step);
            cx.particles.set_float(self.field, i, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 168640 to 1686B0
    #[test]
    fn rounds_to_the_nearest_step() {
        assert_eq!([0.9, 1.0, 1.4, -1.0, -1.1].map(|v| quantized(v, 2.0)), [0.0, 2.0, 2.0, 0.0, -2.0]);
        assert_eq!(quantized(7.0, -5.0), 5.0);
    }

    #[test]
    fn a_step_of_nothing_or_a_broken_one_changes_nothing() {
        assert_eq!(quantized(1.25, 0.0), 1.25);
        assert_eq!(quantized(1.25, f32::NAN), 1.25);
    }
}
