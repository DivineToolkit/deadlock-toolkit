// Turns how much of a particle can be seen into one of its numbers. The game answers 1 for every place (client `186E4A0`).
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RemapVisibilityScalar", list: List::Operators, engine: &[0x1CFF80], notes: &[], build };

const VISIBLE: f32 = 1.0;

struct Remap {
    field: Attribute,
    value: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    // The engine does not read the first, and asks with the second.
    b.ignore(&["m_nFieldInput", "m_flRadiusScale"]);
    let input = [b.float("m_flInputMin")?, b.float("m_flInputMax")?];
    let output = [b.float("m_flOutputMin")?, b.float("m_flOutputMax")?];
    let output = if matches!(field, Attribute::ALPHA | Attribute::ALPHA2) { output.map(math::saturate) } else { output };
    Ok(Built::operator(Remap { field, value: remapped(VISIBLE, input, output) }))
}

fn remapped(v: f32, [low, high]: [f32; 2], [from, to]: [f32; 2]) -> f32 {
    if low == high {
        return if v - high < 0.0 { from } else { to };
    }
    math::saturate((v - low) / (high - low)) * (to - from) + from
}

impl Operator for Remap {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set() | Attribute::RADIUS.set(), writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        for i in 0..cx.particles.len() {
            let current = cx.particles.float(self.field, i);
            cx.particles.set_float(self.field, i, (self.value - current) * strength + current);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1D0100 to 1D0170
    #[test]
    fn what_can_be_seen_is_taken_between_the_two_ranges() {
        assert_eq!(remapped(1.0, [0.0, 1.0], [2.0, 6.0]), 6.0);
        assert_eq!(remapped(1.0, [0.0, 4.0], [2.0, 6.0]), 3.0);
        assert_eq!(remapped(1.0, [2.0, 4.0], [2.0, 6.0]), 2.0);
        assert_eq!(remapped(1.0, [0.0, 0.001], [2.0, 6.0]), 6.0);
        // A range without width is a step.
        assert_eq!(remapped(1.0, [1.0, 1.0], [2.0, 6.0]), 6.0);
        assert_eq!(remapped(1.0, [1.5, 1.5], [2.0, 6.0]), 2.0);
    }
}
