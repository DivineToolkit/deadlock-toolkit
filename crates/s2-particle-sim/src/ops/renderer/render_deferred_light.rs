// Lights that this game never makes: the client does nothing with what it is given (client `19B0250`).
use s2_particle_sim::draw::{DrawCx, LightBatch, LightSettings};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RenderDeferredLight", list: List::Renderers, engine: &[0x2F5140, 0x2F4CD0, 0x2F4B20], notes: &[], build };

struct Deferred(AttributeSet);

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let own = [Attribute::POSITION, Attribute::RADIUS, Attribute::TINT, Attribute::ALPHA, Attribute::ID, Attribute::NORMAL];
    let mut reads = own.into_iter().fold(b.attribute("m_nAlpha2Field")?.set(), AttributeSet::with);
    let tested = ["m_nAlphaTestPointField", "m_nAlphaTestRangeField", "m_nAlphaTestSharpnessField"];
    if b.bool_or("m_bUseTexture", false)? {
        reads = reads.with(Attribute::ROTATION);
        for field in tested {
            reads = reads.with(b.attribute(field)?);
        }
    }
    b.ignore(&tested);
    b.ignore(&[
        "m_flRadiusScale",
        "m_flAlphaScale",
        "m_vecColorScale",
        "m_nColorBlendType",
        "m_bUseAlphaTestWindow",
        "m_hTexture",
        "m_flLightDistance",
        "m_flStartFalloff",
        "m_flDistanceFalloff",
        "m_flSpotFoV",
        "m_nHSVShiftControlPoint",
        "m_bIgnoreParticleLightsDisabled",
    ]);
    Ok(Built::renderer(Deferred(reads)))
}

impl Renderer for Deferred {
    type Batch = LightBatch;
    type State = ();

    fn access(&self) -> Access {
        Access { reads: self.0, keep_order: true, ..Access::default() }
    }

    fn settings(&self) -> LightSettings {
        LightSettings::default()
    }

    fn draw(&self, (): &(), _cx: &mut DrawCx<'_>, _out: &mut LightBatch) {}
}
