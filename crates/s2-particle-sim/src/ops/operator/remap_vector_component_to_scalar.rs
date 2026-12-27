// Copies one part of a vector to a number.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RemapVectorComponentToScalar", list: List::Operators, engine: &[0x1F9740], notes: &[], build };

struct Remap {
    from: Attribute,
    to: Attribute,
    component: usize,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let from = b.attribute("m_nFieldInput")?;
    let to = b.attribute("m_nFieldOutput")?;
    let component = b.int("m_nComponent")?;
    if from.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldInput = {from}") }));
    }
    if to.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {to}") }));
    }
    match usize::try_from(component) {
        Ok(component @ 0..=2) => Ok(Built::operator(Remap { from, to, component })),
        _ => Err(BuildError(Reason::Field { field: format!("m_nComponent = {component}") })),
    }
}

impl Operator for Remap {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.to.set(), reads: self.from.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        // Colours and opacities are kept between 0 and 1.
        let part = (0xC100C0u64 | 0x10080) >> self.to.index() & 1 != 0;
        for i in 0..cx.particles.len() {
            let v = cx.particles.vector(self.from, i)[self.component];
            cx.particles.set_float(self.to, i, if part { math::saturate(v) } else { v });
        }
    }
}
