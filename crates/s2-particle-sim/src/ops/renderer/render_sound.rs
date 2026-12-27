// Plays a sound for each particle; it draws nothing.
use s2_particle_sim::draw::{DrawCx, Nothing};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RenderSound", list: List::Renderers, engine: &[0x2FFF50, 0x2FFE60, 0x2FFCF0], notes: &[], build };

/// The attributes that a sound's level, length, pitch and volume come from.
struct Sound([Attribute; 4]);

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    b.ignore(&[
        "VisibilityInputs",
        "m_bCannotBeRefracted",
        "m_flDurationScale",
        "m_flSndLvlScale",
        "m_flPitchScale",
        "m_flVolumeScale",
        "m_nChannel",
        "m_nCPReference",
        "m_pszSoundName",
        "m_bSuppressStopSoundEvent",
    ]);
    b.differs(Reason::Unseen("plays a sound at its particles"));
    let fields = ["m_nSndLvlField", "m_nDurationField", "m_nPitchField", "m_nVolumeField"];
    let [level, duration, pitch, volume] = fields.map(|f| b.attribute(f));
    Ok(Built::renderer(Sound([level?, duration?, pitch?, volume?])))
}

impl Renderer for Sound {
    type Batch = Nothing;
    type State = ();

    fn access(&self) -> Access {
        let own = Attribute::ID.set().with(Attribute::POSITION);
        Access { reads: self.0.into_iter().fold(own, AttributeSet::with), writes: Attribute::ID.set(), keep_order: true, ..Access::default() }
    }

    fn settings(&self) -> Nothing {
        Nothing
    }

    fn draw(&self, (): &(), _cx: &mut DrawCx<'_>, _out: &mut Nothing) {}
}
