//! What the alpha channel of a material's colour texture means, and the material edits that make it show as
//! transparency. Built from the shader files' channel processors and the game's materials and textures:
//!
//! - `pbr.vfx` `g_tColor`: opaque, alpha is metalness (`TextureMetalness1`); with `F_ALPHA_TEST` or
//!   `F_TRANSLUCENT` (never both) alpha is translucency and metalness comes from `g_tMetalness`.
//! - `generic.vfx` `g_tColor`: the same features; opaque, no input fills alpha.
//! - `environment_texture_set.vfx` `g_tColor1`: alpha is the tint mask; the shader has no alpha feature.
//!
//! The texture work (rebuilding the colour texture, making `g_tMetalness`) is the caller's.

use crate::{Error, Kind, Material, Result, TextureOrigin, Value};

/// How a material uses its colour alpha as transparency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AlphaMode {
    /// `F_ALPHA_TEST`: cut out below the reference.
    AlphaTest,
    /// `F_TRANSLUCENT`: blended.
    Translucent,
}

/// What the colour texture's alpha channel holds for the shader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AlphaMeaning {
    /// pbr without an alpha feature: the channel is metalness.
    Metalness,
    /// The channel is translucency, used as the mode says.
    Translucency(AlphaMode),
    /// environment_texture_set: the tint mask.
    TintMask,
    /// No input fills the channel (generic without an alpha feature).
    Unused,
    /// Both alpha features are set, which the shader's rules forbid.
    Conflicting,
}

/// How the compiler builds a colour texture for one alpha meaning (the shader file's channel processors).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packing {
    /// The input variable of the colour.
    pub rgb_from: &'static str,
    /// The mip filter of RGB.
    pub rgb_mip: &'static str,
    /// The input variable of alpha; `None` when nothing fills it.
    pub alpha_from: Option<&'static str>,
    /// The mip filter of alpha.
    pub alpha_mip: Option<&'static str>,
}

impl Packing {
    /// The mip filters the texture compiler records (RED2 `Texture Compiler Version Mip …`), sorted.
    pub fn mips(&self) -> Vec<&'static str> {
        let mut v = vec![self.rgb_mip];
        v.extend(self.alpha_mip);
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// The colour slot of a covered shader and what its alpha means for this material.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorAlpha<'m> {
    pub shader: &'static str,
    pub slot: &'static str,
    /// The texture the slot names, if any.
    pub texture: Option<&'m str>,
    pub meaning: AlphaMeaning,
    /// The packing the compiler gives the colour texture for this meaning (`None` for [`AlphaMeaning::Conflicting`]).
    pub packing: Option<Packing>,
    /// The alpha test cut-off param (`g_flAlphaTestReference1`) and the opacity param (`g_flOpacityScale1`) of the
    /// shader, when it has alpha modes.
    pub reference: Option<&'static str>,
    pub opacity: Option<&'static str>,
}

struct ShaderAlpha {
    shader: &'static str,
    slot: &'static str,
    color: &'static str,
    translucency: &'static str,
    /// Alpha without an alpha feature: its input and meaning.
    opaque: (Option<&'static str>, AlphaMeaning),
    /// The alpha features, if the shader has them.
    modes: bool,
    reference: &'static str,
    opacity: &'static str,
    /// Defaults most game materials of each kind carry: (name, value) for alpha test and translucent.
    alpha_test_params: &'static [(&'static str, f32)],
    translucent_params: &'static [(&'static str, f32)],
    /// Metalness moves to this texture slot when alpha becomes translucency.
    metalness: Option<&'static str>,
    /// Features that require the other mode (cleared), and features the mode's rules forbid (blockers).
    requires_translucent: &'static [&'static str],
    requires_alpha_test: &'static [&'static str],
    translucent_excludes: &'static [&'static str],
}

const SHADERS: [ShaderAlpha; 3] = [
    ShaderAlpha {
        shader: "pbr.vfx",
        slot: "g_tColor",
        color: "TextureColor1",
        translucency: "TextureTranslucency1",
        opaque: (Some("TextureMetalness1"), AlphaMeaning::Metalness),
        modes: true,
        reference: "g_flAlphaTestReference1",
        opacity: "g_flOpacityScale1",
        alpha_test_params: &[("g_flAlphaAnglePower1", 0.0), ("g_flAlphaTestReference1", 0.5)],
        translucent_params: &[("g_flAlphaAnglePower1", 0.0), ("g_flOpacityScale1", 1.0)],
        metalness: Some("g_tMetalness"),
        requires_translucent: &["F_ADDITIVE_BLEND", "F_WRITE_DEPTH_BEFORE_ALPHA_BLENDING"],
        requires_alpha_test: &["F_USE_FRONT_FACE_NORMALS_FOR_BACK_FACES"],
        translucent_excludes: &["F_OVERRIDE_BLOOM_AMOUNT", "F_SHEEN", "F_GLASS", "F_CLOAK"],
    },
    ShaderAlpha {
        shader: "generic.vfx",
        slot: "g_tColor",
        color: "TextureColor",
        translucency: "TextureTranslucency",
        opaque: (None, AlphaMeaning::Unused),
        modes: true,
        reference: "g_flAlphaTestReference",
        opacity: "g_flOpacityScale",
        alpha_test_params: &[("g_flAlphaTestReference", 0.5)],
        translucent_params: &[("g_flOpacityScale", 1.0)],
        metalness: None,
        requires_translucent: &["F_ADDITIVE_BLEND"],
        requires_alpha_test: &[],
        translucent_excludes: &["F_PAINT_VERTEX_COLORS"],
    },
    ShaderAlpha {
        shader: "environment_texture_set.vfx",
        slot: "g_tColor1",
        color: "TextureColor1",
        translucency: "",
        opaque: (Some("TextureTintMask1"), AlphaMeaning::TintMask),
        modes: false,
        reference: "",
        opacity: "",
        alpha_test_params: &[],
        translucent_params: &[],
        metalness: None,
        requires_translucent: &[],
        requires_alpha_test: &[],
        translucent_excludes: &[],
    },
];

/// The shaders the alpha rules cover (the three hero materials use).
pub const COVERED: [&str; 3] = ["pbr.vfx", "generic.vfx", "environment_texture_set.vfx"];

fn table(shader: &str) -> Option<&'static ShaderAlpha> {
    SHADERS.iter().find(|s| s.shader.eq_ignore_ascii_case(shader))
}

fn feature(m: &Material<'_>, name: &str) -> i32 {
    match m.get(Kind::Int, name) {
        Some(Value::Int(v)) => v,
        _ => 0,
    }
}

fn packing(s: &ShaderAlpha, meaning: AlphaMeaning) -> Option<Packing> {
    Some(match meaning {
        AlphaMeaning::Translucency(mode) => Packing {
            rgb_from: s.color,
            rgb_mip: "AlphaWeighted",
            alpha_from: Some(s.translucency),
            alpha_mip: Some(if mode == AlphaMode::AlphaTest { "PreserveCoverage" } else { "Box" }),
        },
        AlphaMeaning::Conflicting => return None,
        _ => Packing { rgb_from: s.color, rgb_mip: "Box", alpha_from: s.opaque.0, alpha_mip: s.opaque.0.map(|_| "Box") },
    })
}

/// The params game materials of this shader and mode carry, with the value most of them carry (the shader's
/// default): what a plan inserts when the material lacks them. Empty for a shader the rules do not cover.
pub fn defaults(shader: &str, mode: AlphaMode) -> &'static [(&'static str, f32)] {
    match (table(shader), mode) {
        (Some(s), AlphaMode::AlphaTest) => s.alpha_test_params,
        (Some(s), AlphaMode::Translucent) => s.translucent_params,
        (None, _) => &[],
    }
}

/// What the colour texture's alpha means for this material; `None` for a shader the rules do not cover.
pub fn color_alpha<'m>(m: &'m Material<'_>) -> Option<ColorAlpha<'m>> {
    let s = table(m.shader())?;
    let (at, tr) = if s.modes { (feature(m, "F_ALPHA_TEST") != 0, feature(m, "F_TRANSLUCENT") != 0) } else { (false, false) };
    let meaning = match (at, tr) {
        (true, true) => AlphaMeaning::Conflicting,
        (true, false) => AlphaMeaning::Translucency(AlphaMode::AlphaTest),
        (false, true) => AlphaMeaning::Translucency(AlphaMode::Translucent),
        (false, false) => s.opaque.1,
    };
    let texture = match m.get(Kind::Texture, s.slot) {
        Some(Value::Texture(t)) => Some(t),
        _ => None,
    };
    let modes = |p: &'static str| s.modes.then_some(p);
    Some(ColorAlpha {
        shader: s.shader,
        slot: s.slot,
        texture,
        meaning,
        packing: packing(s, meaning),
        reference: modes(s.reference),
        opacity: modes(s.opacity),
    })
}

/// One material edit of an [`AlphaPlan`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Edit {
    /// Set the int param, inserting it if absent.
    SetInt { name: &'static str, value: i32 },
    /// Insert the float param with this value if the material lacks it (an existing value is kept).
    DefaultFloat { name: &'static str, value: f32 },
    /// Remove a feature (it falls back to 0, as game files leave unset features out).
    ClearFeature { name: String },
    /// Point this slot at the new metalness texture (inserted if absent).
    SetMetalnessTexture { slot: &'static str },
}

/// The colour texture the material needs after the plan: what fills RGB and alpha and the mip filters.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorTexturePlan {
    pub slot: &'static str,
    pub packing: Packing,
}

/// The metalness texture to make: the old colour alpha, one channel.
#[derive(Debug, Clone, PartialEq)]
pub struct MetalnessPlan {
    pub slot: &'static str,
    /// The compiler's format for the slot.
    pub format: &'static str,
    pub mip: &'static str,
    /// The input it is built from in the shader (`TextureMetalness1`): the colour texture's current alpha.
    pub from: &'static str,
}

/// The material edits that make the colour texture's alpha show as `mode`, and the texture work they rely on.
#[derive(Debug, Clone, PartialEq)]
pub struct AlphaPlan {
    pub mode: AlphaMode,
    pub before: AlphaMeaning,
    /// In order; applied by [`AlphaPlan::apply`].
    pub edits: Vec<Edit>,
    /// Features set on the material that the shader's rules forbid with this mode; the plan does not clear them
    /// (they change the look), so [`AlphaPlan::apply`] refuses while any is set.
    pub blockers: Vec<String>,
    /// How the colour texture must be built: translucency in alpha, alpha-weighted colour, the mode's mip filter.
    pub color: ColorTexturePlan,
    /// A metalness texture to make from the old alpha, when the material has none and alpha held metalness.
    pub metalness: Option<MetalnessPlan>,
}

/// Plans the edits for `mode`. Errors for a shader the rules do not cover or one without alpha features.
pub fn plan(m: &Material<'_>, mode: AlphaMode) -> Result<AlphaPlan> {
    let s = table(m.shader()).ok_or_else(|| Error::Alpha(format!("{} is not a shader the alpha rules cover", m.shader())))?;
    if !s.modes {
        return Err(Error::Alpha(format!("{} has no alpha test or translucency; its colour alpha is the tint mask", s.shader)));
    }
    let before = color_alpha(m).map_or(AlphaMeaning::Unused, |c| c.meaning);
    let (on, off, params) = match mode {
        AlphaMode::AlphaTest => ("F_ALPHA_TEST", "F_TRANSLUCENT", s.alpha_test_params),
        AlphaMode::Translucent => ("F_TRANSLUCENT", "F_ALPHA_TEST", s.translucent_params),
    };
    let mut edits = Vec::new();
    if feature(m, off) != 0 {
        edits.push(Edit::ClearFeature { name: off.to_owned() });
    }
    // Features that need the mode being left.
    let orphaned = if mode == AlphaMode::AlphaTest { s.requires_translucent } else { s.requires_alpha_test };
    for f in orphaned {
        if feature(m, f) != 0 {
            edits.push(Edit::ClearFeature { name: (*f).to_owned() });
        }
    }
    if feature(m, on) != 1 {
        edits.push(Edit::SetInt { name: on, value: 1 });
    }
    for &(name, value) in params {
        if m.get(Kind::Float, name).is_none() {
            edits.push(Edit::DefaultFloat { name, value });
        }
    }
    let blockers = if mode == AlphaMode::Translucent {
        s.translucent_excludes.iter().filter(|f| feature(m, f) != 0).map(|f| (*f).to_owned()).collect()
    } else {
        Vec::new()
    };
    let metalness = match s.metalness {
        Some(slot) if before == AlphaMeaning::Metalness && m.get(Kind::Texture, slot).is_none() => {
            edits.push(Edit::SetMetalnessTexture { slot });
            Some(MetalnessPlan { slot, format: "ATI1N", mip: "Box", from: "TextureMetalness1" })
        }
        _ => None,
    };
    let packing = packing(s, AlphaMeaning::Translucency(mode)).ok_or_else(|| Error::Alpha("no packing".into()))?;
    Ok(AlphaPlan { mode, before, edits, blockers, color: ColorTexturePlan { slot: s.slot, packing }, metalness })
}

impl AlphaPlan {
    /// Applies the material edits. `metalness_texture` is the `.vtex` made from the old alpha (required when
    /// [`AlphaPlan::metalness`] is set); it is a standalone texture, so the RED2 child list does not name it.
    /// Nothing changes if an edit is refused.
    pub fn apply(&self, m: &mut Material<'_>, metalness_texture: Option<&str>) -> Result<()> {
        if !self.blockers.is_empty() {
            return Err(Error::Alpha(format!("the shader's rules forbid {:?} with {:?}", self.blockers, self.mode)));
        }
        if self.metalness.is_some() && metalness_texture.is_none() {
            return Err(Error::Alpha("the plan needs a metalness texture".into()));
        }
        let mut out = m.clone();
        for e in &self.edits {
            match e {
                Edit::SetInt { name, value } => {
                    if out.get(Kind::Int, name).is_some() {
                        out.set_int(name, *value)?;
                    } else {
                        out.insert(Kind::Int, name, Value::Int(*value))?;
                    }
                }
                Edit::DefaultFloat { name, value } => {
                    if out.get(Kind::Float, name).is_none() {
                        out.insert(Kind::Float, name, Value::Float(*value))?;
                    }
                }
                Edit::ClearFeature { name } => {
                    if out.get(Kind::Int, name).is_some() {
                        out.remove(Kind::Int, name)?;
                    }
                }
                Edit::SetMetalnessTexture { slot } => {
                    let path = metalness_texture.ok_or_else(|| Error::Alpha("the plan needs a metalness texture".into()))?;
                    if out.get(Kind::Texture, slot).is_some() {
                        out.set_texture_as(slot, path, TextureOrigin::Standalone)?;
                    } else {
                        out.insert_texture(slot, path, TextureOrigin::Standalone)?;
                    }
                }
            }
        }
        *m = out;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Mat;

    fn opaque() -> Vec<u8> {
        Mat { ints: vec![("F_SELF_ILLUM", 1), ("g_nCount", -7)], floats: vec![("g_flSelfIllumScale1", 1.0)], ..Mat::sample() }.build()
    }

    #[test]
    fn meaning_follows_the_features() {
        let bytes = opaque();
        let m = Material::parse(&bytes).unwrap();
        let c = color_alpha(&m).unwrap();
        assert_eq!((c.slot, c.meaning, c.texture), ("g_tColor", AlphaMeaning::Metalness, Some("materials/test/a.vtex")));
        assert_eq!(c.packing.unwrap().alpha_from, Some("TextureMetalness1"));
        assert_eq!(c.packing.unwrap().mips(), ["Box"]);
        assert_eq!((c.reference, c.opacity), (Some("g_flAlphaTestReference1"), Some("g_flOpacityScale1")));
        let bytes = Mat::sample().build();
        let m = Material::parse(&bytes).unwrap();
        let c = color_alpha(&m).unwrap();
        assert_eq!(c.meaning, AlphaMeaning::Translucency(AlphaMode::AlphaTest));
        assert_eq!(c.packing.unwrap().mips(), ["AlphaWeighted", "PreserveCoverage"]);
        let bytes = Mat { ints: vec![("F_ALPHA_TEST", 1), ("F_TRANSLUCENT", 1)], ..Mat::sample() }.build();
        assert_eq!(color_alpha(&Material::parse(&bytes).unwrap()).unwrap().meaning, AlphaMeaning::Conflicting);
    }

    #[test]
    fn alpha_test_plan_on_an_opaque_material() {
        let bytes = opaque();
        let mut m = Material::parse(&bytes).unwrap();
        let p = plan(&m, AlphaMode::AlphaTest).unwrap();
        assert_eq!(p.before, AlphaMeaning::Metalness);
        assert_eq!(
            p.edits,
            [
                Edit::SetInt { name: "F_ALPHA_TEST", value: 1 },
                Edit::DefaultFloat { name: "g_flAlphaAnglePower1", value: 0.0 },
                Edit::DefaultFloat { name: "g_flAlphaTestReference1", value: 0.5 },
                Edit::SetMetalnessTexture { slot: "g_tMetalness" },
            ]
        );
        assert_eq!(p.color.packing.mips(), ["AlphaWeighted", "PreserveCoverage"]);
        assert_eq!(p.metalness.as_ref().map(|x| (x.slot, x.format)), Some(("g_tMetalness", "ATI1N")));
        assert!(p.apply(&mut m, None).is_err());
        p.apply(&mut m, Some("materials/test/a_metal.vtex")).unwrap();
        let out = m.to_bytes().unwrap();
        let back = Material::parse(&out).unwrap();
        assert_eq!(color_alpha(&back).unwrap().meaning, AlphaMeaning::Translucency(AlphaMode::AlphaTest));
        assert_eq!(back.get(Kind::Float, "g_flAlphaTestReference1"), Some(Value::Float(0.5)));
        assert_eq!(back.get(Kind::Texture, "g_tMetalness"), Some(Value::Texture("materials/test/a_metal.vtex")));
        // Standalone: in RERL, not in the child list.
        assert_eq!(back.references().unwrap().len(), 3);
        assert_eq!(back.child_resources().len(), 2);
        // Planned again: nothing left to do.
        let again = plan(&back, AlphaMode::AlphaTest).unwrap();
        assert!(again.edits.is_empty() && again.metalness.is_none());
    }

    #[test]
    fn switching_modes_clears_what_needs_the_old_one() {
        let bytes = Mat { ints: vec![("F_ADDITIVE_BLEND", 1), ("F_TRANSLUCENT", 1)], ..Mat::sample() }.build();
        let m = Material::parse(&bytes).unwrap();
        let p = plan(&m, AlphaMode::AlphaTest).unwrap();
        assert_eq!(p.before, AlphaMeaning::Translucency(AlphaMode::Translucent));
        assert_eq!(
            p.edits[..3],
            [
                Edit::ClearFeature { name: "F_TRANSLUCENT".into() },
                Edit::ClearFeature { name: "F_ADDITIVE_BLEND".into() },
                Edit::SetInt { name: "F_ALPHA_TEST", value: 1 }
            ]
        );
        // Alpha already held translucency: no metalness to move.
        assert!(p.metalness.is_none());
        let bytes = Mat { ints: vec![("F_SHEEN", 1)], ..Mat::sample() }.build();
        let mut m = Material::parse(&bytes).unwrap();
        let p = plan(&m, AlphaMode::Translucent).unwrap();
        assert_eq!(p.blockers, ["F_SHEEN"]);
        assert!(p.apply(&mut m, None).is_err());
    }

    #[test]
    fn shaders_without_alpha_modes_are_refused() {
        let mut v = Mat::sample().data_value();
        crate::testutil::set_member(&mut v, "m_shaderName", s2_kv3::Value::String("environment_texture_set.vfx".into()));
        let bytes = crate::testutil::with_data(&crate::testutil::doc(v, s2_kv3::Version::V5));
        let m = Material::parse(&bytes).unwrap();
        assert_eq!(color_alpha(&m).unwrap().meaning, AlphaMeaning::TintMask);
        assert!(matches!(plan(&m, AlphaMode::AlphaTest), Err(Error::Alpha(_))));
        let mut v = Mat::sample().data_value();
        crate::testutil::set_member(&mut v, "m_shaderName", s2_kv3::Value::String("sky.vfx".into()));
        let bytes = crate::testutil::with_data(&crate::testutil::doc(v, s2_kv3::Version::V5));
        assert!(color_alpha(&Material::parse(&bytes).unwrap()).is_none());
    }
}
