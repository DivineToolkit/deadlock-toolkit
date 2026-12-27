// Pushes by the game's blasts and swinging ropes. The game's answer is that there are none (client `186C880`).
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_ExternalGameImpulseForce", list: List::Forces, engine: &[0x116960, 0x116920], notes: &[], build };

struct Nothing;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // Not evaluated, but it takes its place among the random inputs.
    b.float_input("m_flForceScale")?;
    b.ignore(&["m_bRopes", "m_bRopesZOnly", "m_bExplosions", "m_bParticles"]);
    Ok(Built::force(Nothing))
}

impl Force for Nothing {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), ..Access::default() }
    }

    fn add(&self, _: &mut (), _: &mut StepCx, _: f32, _: &mut [Vec3]) {}
}
