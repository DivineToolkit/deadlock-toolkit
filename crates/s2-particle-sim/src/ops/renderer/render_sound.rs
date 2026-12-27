// Plays a sound for each particle; it draws nothing.
use s2_particle_sim::draw::{DrawCx, Nothing};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RenderSound", list: List::Renderers, engine: &[0x2FFF50, 0x2FFE60, 0x2FFCF0], notes: &[], build };

struct Sound;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    b.ignore(&[
        "VisibilityInputs",
        "m_bCannotBeRefracted",
        "m_flDurationScale",
        "m_flSndLvlScale",
        "m_flPitchScale",
        "m_flVolumeScale",
        "m_nSndLvlField",
        "m_nDurationField",
        "m_nPitchField",
        "m_nVolumeField",
        "m_nChannel",
        "m_nCPReference",
        "m_pszSoundName",
        "m_bSuppressStopSoundEvent",
    ]);
    b.differs(Reason::Unseen("plays a sound at its particles"));
    Ok(Built::renderer(Sound))
}

impl Renderer for Sound {
    type Batch = Nothing;
    type State = ();

    fn access(&self) -> Access {
        Access { keep_order: true, ..Access::default() }
    }

    fn settings(&self) -> Nothing {
        Nothing
    }

    fn draw(&self, (): &(), _cx: &mut DrawCx<'_>, _out: &mut Nothing) {}
}
