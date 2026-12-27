// Gives every new particle one number of the whole system.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_InitFloatCollection", list: List::Initializers, engine: &[0x16EDF0, 0x16F520, 0x148850], notes: &[], build };

struct InitFloat {
    value: FloatValue,
    field: Attribute,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let value = b.float_input("m_InputValue")?;
    let field = b.attribute("m_nOutputField")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nOutputField = {field}") }));
    }
    Ok(Built::initializer(InitFloat { value, field }))
}

impl Initializer for InitFloat {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    // Written as it is, angles too: in radians.
    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let value = self.value.collection(cx);
        for i in new {
            cx.particles.set_float(self.field, i, value);
        }
    }
}
