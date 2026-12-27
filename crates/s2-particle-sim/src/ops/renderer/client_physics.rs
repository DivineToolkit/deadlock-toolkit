// Hands its particles to the game's physics; it draws nothing.
use s2_particle_sim::draw::{DrawCx, Nothing};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_ClientPhysics", list: List::Renderers, engine: &[0x3084C0, 0x308AD0, 0x3085E0, 0x308340], notes: &[], build };

struct Physics;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let kind = b.text_or("m_strPhysicsType", String::new())?;
    // Without a kind it does nothing, unless the game gives it one (`3084C0`, `308340`).
    b.expect("m_strPhysicsType", kind.is_empty());
    b.ignore(&[
        "VisibilityInputs",
        "m_bCannotBeRefracted",
        "m_bStartAsleep",
        "m_flPlayerWakeRadius",
        "m_flVehicleWakeRadius",
        "m_bUseHighQualitySimulation",
        "m_nMaxParticleCount",
        "m_bRespectExclusionVolumes",
        "m_bKillParticles",
        "m_bDeleteSim",
        "m_nControlPoint",
        "m_nForcedSimId",
        "m_nColorBlendType",
        "m_nForcedStatusEffects",
        "m_nNoCollisionAttribute",
        "m_nZeroGravityAttribute",
    ]);
    b.differs(Reason::Unseen("the game can turn its particles into bodies of its physics"));
    Ok(Built::renderer(Physics))
}

impl Renderer for Physics {
    type Batch = Nothing;
    type State = ();

    fn access(&self) -> Access {
        let writes = Attribute::ID.set().with(Attribute::BOX_FLAGS);
        let reads = [0, 1, 8].into_iter().filter_map(Attribute::new).fold(writes, AttributeSet::with);
        Access { reads, writes, live: Attribute::BOX_FLAGS.set(), ..Access::default() }
    }

    fn settings(&self) -> Nothing {
        Nothing
    }

    fn draw(&self, (): &(), _cx: &mut DrawCx<'_>, _out: &mut Nothing) {}
}
