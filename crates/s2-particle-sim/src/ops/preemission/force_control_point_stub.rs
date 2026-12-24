// Only names a control point for the tools; it does nothing when the effect plays.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_ForceControlPointStub", list: List::PreEmission, engine: &[0x17B70], notes: &[], build };

struct Stub;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    b.ignore(&["m_ControlPoint"]);
    Ok(Built::operator(Stub))
}

impl Operator for Stub {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), _: &mut StepCx, _: f32) {}
}
