// Would put a control point at a headset, and does nothing.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SetControlPointToHMD", list: List::PreEmission, engine: &[0x17B70], notes: &[], build };

struct Nothing;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    b.ignore(&["m_nCP1", "m_vecCP1Pos", "m_bOrientToHMD"]);
    Ok(Built::operator(Nothing))
}

impl Operator for Nothing {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), _: &mut StepCx, _: f32) {}
}
