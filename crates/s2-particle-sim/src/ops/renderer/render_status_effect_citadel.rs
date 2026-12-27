// Sets the materials of a model for a status effect, from the numbers its initializer left in the first particle.
use s2_particle_sim::draw::{DrawCx, StatusBatch, StatusSettings};
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_RenderStatusEffectCitadel", list: List::Renderers, engine: &[0x304DA0, 0x304C60, 0x166310], notes: &[], build };

struct Status(StatusSettings);

/// The engine's table (`57B990`): the material's parameter, the attribute it comes from and the part of a vector.
const TABLE: [(&str, usize, Option<usize>); 19] = [
    ("$SFXColorWarpAmount", 3, None),
    ("$SFXNormalAmount", 4, None),
    ("$SFXMetalnessAmount", 5, None),
    ("$SFXRoughnessAmount", 7, None),
    ("$SFXDetailBlendMode", 9, None),
    ("$SFXSelfIllumAmount", 10, None),
    ("$SFXDetailAmount", 12, None),
    ("$SFXDetailTextureScale", 13, None),
    ("$SFXTextureScale", 16, None),
    ("$SFXDetailTextureScrollX", 0, Some(0)),
    ("$SFXDetailTextureScrollY", 0, Some(1)),
    ("$SFXDetailTextureScrollZ", 0, Some(2)),
    ("$SFXTextureScrollX", 2, Some(0)),
    ("$SFXTextureScrollY", 2, Some(1)),
    ("$SFXTextureScrollZ", 2, Some(2)),
    ("$SFXTextureOffsetX", 15, Some(0)),
    ("$SFXTextureOffsetY", 15, Some(1)),
    ("$SFXTextureOffsetZ", 15, Some(2)),
    ("$SFXUseModelUVs", 20, None),
];

fn table() -> impl Iterator<Item = (&'static str, Attribute, Option<usize>)> {
    TABLE.into_iter().filter_map(|(name, field, part)| Some((name, Attribute::new(field as i64)?, part)))
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut settings = StatusSettings::default();
    for (to, field) in [
        (&mut settings.color_warp, "m_pTextureColorWarp"),
        (&mut settings.normal, "m_pTextureNormal"),
        (&mut settings.metalness, "m_pTextureMetalness"),
        (&mut settings.roughness, "m_pTextureRoughness"),
        (&mut settings.self_illum, "m_pTextureSelfIllum"),
        (&mut settings.detail, "m_pTextureDetail"),
    ] {
        *to = b.resource(field)?;
    }
    Ok(Built::renderer(Status(settings)))
}

impl Renderer for Status {
    type Batch = StatusBatch;
    type State = ();

    fn access(&self) -> Access {
        Access { reads: table().fold(AttributeSet::EMPTY, |all, (_, a, _)| all.with(a)), ..Access::default() }
    }

    fn settings(&self) -> StatusSettings {
        self.0.clone()
    }

    fn draw(&self, (): &(), cx: &mut DrawCx<'_>, out: &mut StatusBatch) {
        let p = cx.particles();
        // The engine does not look whether there is one and takes what its memory holds. Not compared with it.
        if p.is_empty() {
            return;
        }
        // -1 leaves the material alone.
        let values = table().map(|(name, a, part)| (name, part.map_or_else(|| p.float(a, 0), |k| p.vector(a, 0)[k])));
        out.values.extend(values.filter(|(_, v)| *v != -1.0));
    }
}
