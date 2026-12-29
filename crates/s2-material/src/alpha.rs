//! What the alpha channel of a material's colour texture means, and the material edits that make it show as
//! transparency. Built from the shader files' channel processors and the game's materials and textures:
//!
//! - `pbr.vfx` `g_tColor`: opaque, alpha is metalness (`TextureMetalness1`); with `F_ALPHA_TEST` or
//!   `F_TRANSLUCENT` (never both) alpha is translucency and metalness comes from `g_tMetalness`.
//! - `generic.vfx` `g_tColor`: the same features; opaque, no input fills alpha.
//! - `environment_texture_set.vfx` `g_tColor1`: alpha is the tint mask; the shader has no alpha feature.
//!
//! The texture work (rebuilding the colour texture, making `g_tMetalness`) is the caller's; [`ColorTexturePlan`]
//! and [`MetalnessPlan`] say what to build.

use std::collections::BTreeMap;

use crate::{Error, Kind, Material, Result, TextureOrigin, Value};

/// How a material uses its colour alpha as transparency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AlphaMode {
    /// `F_ALPHA_TEST`: cut out below the reference. Back faces stay culled (about a fifth of hero alpha-test
    /// materials set `F_RENDER_BACKFACES`; the plan does not), so a hole in a closed body shows the background, not
    /// the inside.
    AlphaTest,
    /// `F_TRANSLUCENT`: blended. The plan sets only the mode; the look features hero translucent materials often
    /// add (`F_WRITE_DEPTH_BEFORE_ALPHA_BLENDING` about half, `F_ADDITIVE_BLEND` over half, `F_RENDER_BACKFACES`
    /// about a sixth) keep their defaults. Without the depth pre-pass ([`PlanOptions::depth_prepass`]) a closed
    /// mesh draws its own far faces in triangle order.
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

/// A mip filter of the texture compiler, by the name its RED2 fingerprint gives (`Texture Compiler Version Mip
/// <name>`) and the shader file's channel processor names. `s2-texture` builds each as the compiler's code does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum MipFilter {
    /// Each texel of a mip is the mean of the four above it.
    Box,
    /// Colour averaged with alpha as the weight, so see-through texels do not bleed their colour into the mips.
    AlphaWeighted,
    /// Alpha kept so that the share of texels at or above 0.5 stays as in the top mip (a fixed 0.5, not the
    /// material's reference).
    PreserveCoverage,
}

impl MipFilter {
    pub fn name(self) -> &'static str {
        match self {
            MipFilter::Box => "Box",
            MipFilter::AlphaWeighted => "AlphaWeighted",
            MipFilter::PreserveCoverage => "PreserveCoverage",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [MipFilter::Box, MipFilter::AlphaWeighted, MipFilter::PreserveCoverage].into_iter().find(|f| f.name() == name)
    }
}

/// The mip filters `s2-texture` builds (`Texture::replace_filtered`, see [`Packing::texture_filters`]).
pub const TOOLKIT_MIP_FILTERS: &[MipFilter] = &[MipFilter::Box, MipFilter::AlphaWeighted, MipFilter::PreserveCoverage];

/// How the compiler builds a colour texture for one alpha meaning (the shader file's channel processors).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packing {
    /// The input variable of the colour.
    pub rgb_from: &'static str,
    /// The mip filter of RGB.
    pub rgb_mip: MipFilter,
    /// The input variable of alpha; `None` when nothing fills it.
    pub alpha_from: Option<&'static str>,
    /// The mip filter of alpha.
    pub alpha_mip: Option<MipFilter>,
}

impl Packing {
    /// The mip filters as `s2-texture` takes them (`Texture::replace_filtered`); alpha with no input is Box.
    /// `None` for a filter on a channel it has no such filter for.
    pub fn texture_filters(&self) -> Option<s2_texture::MipFilters> {
        use s2_texture::{AlphaMips, ColorMips, MipFilters};
        let color = match self.rgb_mip {
            MipFilter::Box => ColorMips::Box,
            MipFilter::AlphaWeighted => ColorMips::AlphaWeighted,
            MipFilter::PreserveCoverage => return None,
        };
        let alpha = match self.alpha_mip {
            None | Some(MipFilter::Box) => AlphaMips::Box,
            Some(MipFilter::PreserveCoverage) => AlphaMips::PreserveCoverage,
            Some(MipFilter::AlphaWeighted) => return None,
        };
        Some(MipFilters::new(color, alpha))
    }

    /// The mip filter names as the texture compiler records them in RED2, sorted.
    pub fn mips(&self) -> Vec<&'static str> {
        let mut v = vec![self.rgb_mip.name()];
        v.extend(self.alpha_mip.map(MipFilter::name));
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Alpha holds translucency (opacity).
    pub fn alpha_is_opacity(&self) -> bool {
        self.alpha_from.is_some_and(|a| a.starts_with("TextureTranslucency"))
    }
}

/// A channel of a texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorChannel {
    R,
    G,
    B,
    A,
}

/// The colour space a channel is stored in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorSpace {
    Linear,
    Srgb,
}

/// The game's metalness texture for metalness 0 everywhere: ATI1N, 4×4, one mip, R = 0, compiled with Box, and the
/// `g_tMetalness` of 538 game materials (167 pbr alpha test, 370 pbr translucent, one zipline).
pub const DEFAULT_METAL: &str = "materials/default/default_metal_tga_9e174e3d.vtex";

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
    /// The feature that writes depth before blending (translucent only).
    depth_prepass: Option<&'static str>,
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
        depth_prepass: Some("F_WRITE_DEPTH_BEFORE_ALPHA_BLENDING"),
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
        depth_prepass: None,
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
        depth_prepass: None,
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
            rgb_mip: MipFilter::AlphaWeighted,
            alpha_from: Some(s.translucency),
            alpha_mip: Some(if mode == AlphaMode::AlphaTest { MipFilter::PreserveCoverage } else { MipFilter::Box }),
        },
        AlphaMeaning::Conflicting => return None,
        _ => Packing { rgb_from: s.color, rgb_mip: MipFilter::Box, alpha_from: s.opaque.0, alpha_mip: s.opaque.0.map(|_| MipFilter::Box) },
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

/// Which materials name each texture, over a set of materials the caller adds (e.g. every material a mod and the
/// game ship). Texture paths are compared without case.
#[derive(Debug, Clone, Default)]
pub struct TextureUsers {
    users: BTreeMap<String, Vec<String>>,
}

impl TextureUsers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records every texture param of the material at `path`.
    pub fn add(&mut self, path: &str, m: &Material<'_>) {
        for (_, t) in m.textures() {
            let v = self.users.entry(t.to_ascii_lowercase()).or_default();
            if !v.iter().any(|p| p == path) {
                v.push(path.to_owned());
            }
        }
    }

    /// The materials naming `texture`.
    pub fn users(&self, texture: &str) -> &[String] {
        self.users.get(&texture.to_ascii_lowercase()).map_or(&[], Vec::as_slice)
    }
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

/// The colour texture the material needs after the plan.
///
/// What the engine needs: alpha = opacity in the texture the slot names, in a format the slot binds ([`Self::formats`]).
/// The mip filters ([`Self::packing`]) are what the game's compiler uses for the mode; the engine does not read them
/// (it samples whatever mips the file has), so they are quality: box-filtered alpha thins cut-outs at a distance
/// and colour that is not alpha-weighted fringes at the edges. `s2-texture` builds them with
/// `Texture::replace_filtered(0, image, packing.texture_filters())`, which also names them in the texture's RED2.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorTexturePlan {
    pub slot: &'static str,
    /// The texture the slot names now.
    pub texture: Option<String>,
    /// What fills RGB and alpha, and the compiler's mip filters for the mode.
    pub packing: Packing,
    /// Formats the compiler builds the slot in (3,241 of the game's 3,248 pbr colour textures are BC7).
    pub formats: &'static [&'static str],
    /// The cut-off the alpha is tested at (the material's reference, or the plan's default); `None` when translucent.
    pub reference: Option<f32>,
}

impl ColorTexturePlan {
    /// Whether `s2-texture` builds every mip filter of [`Self::packing`] ([`TOOLKIT_MIP_FILTERS`]) for a texture of
    /// `width` x `height`: filters other than box need power-of-two sides there.
    pub fn toolkit_builds_mips(&self, width: u32, height: u32) -> bool {
        let known = std::iter::once(self.packing.rgb_mip).chain(self.packing.alpha_mip).all(|f| TOOLKIT_MIP_FILTERS.contains(&f));
        known && self.packing.texture_filters().is_some_and(|f| f.is_box() || (width.is_power_of_two() && height.is_power_of_two()))
    }
}

/// How large the metalness texture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SizeRule {
    /// The colour texture's size: it is the old colour alpha texel for texel. A constant
    /// metalness may be any size (the game's own go down to 4×4; 97 of 347 own metalness textures match their
    /// colour texture's size, the rest are smaller).
    ColorTexture,
}

/// The metalness texture to make: the old colour alpha, one channel, as the shader file compiles `g_tMetalness`.
#[derive(Debug, Clone, PartialEq)]
pub struct MetalnessPlan {
    pub slot: &'static str,
    /// The channel the slot's processor fills (`TextureMetalness1` into R).
    pub channel: ColorChannel,
    pub color_space: ColorSpace,
    /// The compiler's format for the slot (output format 24; all 347 own metalness textures of game pbr materials).
    pub format: &'static str,
    pub mip: MipFilter,
    pub size: SizeRule,
    /// The input it is built from in the shader (`TextureMetalness1`): the colour texture's current alpha.
    pub from: &'static str,
    /// Where the old alpha is 0 everywhere: name [`DEFAULT_METAL`] instead of building a texture.
    pub zero_texture: &'static str,
}

impl MetalnessPlan {
    /// Whether `s2-texture` can make this texture: `s2_texture::ati1n_texture` with the old alpha in R lays one out
    /// as the compiler does (Box mips, whole chain).
    pub fn toolkit_builds(&self) -> bool {
        TOOLKIT_MIP_FILTERS.contains(&self.mip)
    }
}

/// What the plan wants the caller to know.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum PlanNote {
    /// Other materials name the colour texture too: write the new texture at a new path
    /// (`set_texture_as(slot, path, TextureOrigin::Standalone)`), or they get its opacity as their metalness.
    SharedColorTexture { texture: String, users: Vec<String> },
    /// The material already names a metalness texture: the plan keeps it, and the colour alpha's metalness is not
    /// carried over (no game material is opaque with a `g_tMetalness`).
    KeepsMetalness { texture: String },
}

/// Choices the plan leaves to the caller.
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct PlanOptions<'u> {
    /// Translucent only: also set `F_WRITE_DEPTH_BEFORE_ALPHA_BLENDING`, so a closed mesh hides its own far faces.
    /// 53 of the game's 101 hero translucent pbr materials set it; no feature, shader or name tells which, so it is
    /// the modder's choice.
    pub depth_prepass: bool,
    /// Who names which texture, and this material's own path among them: the plan notes a shared colour texture.
    pub users: Option<(&'u TextureUsers, &'u str)>,
}

impl<'u> PlanOptions<'u> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn depth_prepass(mut self, on: bool) -> Self {
        self.depth_prepass = on;
        self
    }

    pub fn users(mut self, users: &'u TextureUsers, path: &'u str) -> Self {
        self.users = Some((users, path));
        self
    }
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
    /// The colour texture to build.
    pub color: ColorTexturePlan,
    /// A metalness texture to make from the old alpha, when the material has none and alpha held metalness.
    pub metalness: Option<MetalnessPlan>,
    pub notes: Vec<PlanNote>,
}

/// Plans the edits for `mode` with the default options. Errors for a shader the rules do not cover or one without
/// alpha features.
pub fn plan(m: &Material<'_>, mode: AlphaMode) -> Result<AlphaPlan> {
    plan_with(m, mode, PlanOptions::default())
}

/// [`plan`] with the caller's choices.
pub fn plan_with(m: &Material<'_>, mode: AlphaMode, options: PlanOptions<'_>) -> Result<AlphaPlan> {
    let s = table(m.shader()).ok_or_else(|| Error::Alpha(format!("{} is not a shader the alpha rules cover", m.shader())))?;
    if !s.modes {
        return Err(Error::Alpha(format!("{} has no alpha test or translucency; its colour alpha is the tint mask", s.shader)));
    }
    let prepass = match (options.depth_prepass, mode, s.depth_prepass) {
        (false, _, _) => None,
        (true, AlphaMode::Translucent, Some(f)) => Some(f),
        (true, AlphaMode::AlphaTest, _) => return Err(Error::Alpha("the depth pre-pass needs translucency".into())),
        (true, _, None) => return Err(Error::Alpha(format!("{} has no depth pre-pass feature", s.shader))),
    };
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
    if let Some(f) = prepass.filter(|f| feature(m, f) != 1) {
        edits.push(Edit::SetInt { name: f, value: 1 });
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
    let mut notes = Vec::new();
    let metalness = match s.metalness {
        Some(slot) if before == AlphaMeaning::Metalness => match m.get(Kind::Texture, slot) {
            Some(Value::Texture(t)) => {
                notes.push(PlanNote::KeepsMetalness { texture: t.to_owned() });
                None
            }
            _ => {
                edits.push(Edit::SetMetalnessTexture { slot });
                Some(MetalnessPlan {
                    slot,
                    channel: ColorChannel::R,
                    color_space: ColorSpace::Linear,
                    format: "ATI1N",
                    mip: MipFilter::Box,
                    size: SizeRule::ColorTexture,
                    from: "TextureMetalness1",
                    zero_texture: DEFAULT_METAL,
                })
            }
        },
        _ => None,
    };
    let texture = match m.get(Kind::Texture, s.slot) {
        Some(Value::Texture(t)) => Some(t.to_owned()),
        _ => None,
    };
    if let (Some(t), Some((users, path))) = (&texture, options.users) {
        let others: Vec<String> = users.users(t).iter().filter(|p| !p.eq_ignore_ascii_case(path)).cloned().collect();
        if !others.is_empty() {
            notes.push(PlanNote::SharedColorTexture { texture: t.clone(), users: others });
        }
    }
    let reference = (mode == AlphaMode::AlphaTest).then(|| match m.get(Kind::Float, s.reference) {
        Some(Value::Float(r)) => r,
        _ => params.iter().find(|(n, _)| *n == s.reference).map_or(0.5, |(_, v)| *v),
    });
    let packing = packing(s, AlphaMeaning::Translucency(mode)).ok_or_else(|| Error::Alpha("no packing".into()))?;
    let color = ColorTexturePlan { slot: s.slot, texture, packing, formats: &["BC7"], reference };
    Ok(AlphaPlan { mode, before, edits, blockers, color, metalness, notes })
}

impl AlphaPlan {
    /// Applies the material edits. `metalness_texture` is the `.vtex` for `g_tMetalness` (required when
    /// [`AlphaPlan::metalness`] is set): one built from the old alpha, or [`DEFAULT_METAL`] where the old alpha is 0
    /// everywhere. It is set as a standalone texture, so the RED2 child list does not name it. Nothing changes if an
    /// edit is refused.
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

    #[test]
    fn alpha_test_clears_every_feature_that_needs_translucency() {
        let bytes = Mat { ints: vec![("F_ADDITIVE_BLEND", 1), ("F_TRANSLUCENT", 1), ("F_WRITE_DEPTH_BEFORE_ALPHA_BLENDING", 1)], ..Mat::sample() }.build();
        let m = Material::parse(&bytes).unwrap();
        let p = plan(&m, AlphaMode::AlphaTest).unwrap();
        let cleared: Vec<&str> = p.edits.iter().filter_map(|e| if let Edit::ClearFeature { name } = e { Some(name.as_str()) } else { None }).collect();
        assert_eq!(cleared, ["F_TRANSLUCENT", "F_ADDITIVE_BLEND", "F_WRITE_DEPTH_BEFORE_ALPHA_BLENDING"]);
        // The depth pre-pass alone on an alpha-tested material (23 game files) is cleared too.
        let bytes = Mat { ints: vec![("F_ALPHA_TEST", 1), ("F_WRITE_DEPTH_BEFORE_ALPHA_BLENDING", 1)], ..Mat::sample() }.build();
        let p = plan(&Material::parse(&bytes).unwrap(), AlphaMode::AlphaTest).unwrap();
        assert!(p.edits.contains(&Edit::ClearFeature { name: "F_WRITE_DEPTH_BEFORE_ALPHA_BLENDING".into() }));
        // And the other way: front-face normals need alpha test.
        let bytes = Mat { ints: vec![("F_ALPHA_TEST", 1), ("F_USE_FRONT_FACE_NORMALS_FOR_BACK_FACES", 1)], ..Mat::sample() }.build();
        let p = plan(&Material::parse(&bytes).unwrap(), AlphaMode::Translucent).unwrap();
        assert_eq!(
            p.edits[..2],
            [Edit::ClearFeature { name: "F_ALPHA_TEST".into() }, Edit::ClearFeature { name: "F_USE_FRONT_FACE_NORMALS_FOR_BACK_FACES".into() }]
        );
    }

    #[test]
    fn every_translucency_blocker_blocks_and_alpha_test_has_none() {
        for f in ["F_CLOAK", "F_GLASS", "F_OVERRIDE_BLOOM_AMOUNT", "F_SHEEN"] {
            let bytes = Mat { ints: vec![(f, 1)], ..Mat::sample() }.build();
            let mut m = Material::parse(&bytes).unwrap();
            let p = plan(&m, AlphaMode::Translucent).unwrap();
            assert_eq!(p.blockers, [f]);
            assert!(p.apply(&mut m, Some(DEFAULT_METAL)).is_err());
            assert!(plan(&m, AlphaMode::AlphaTest).unwrap().blockers.is_empty());
        }
    }

    #[test]
    fn the_plan_says_what_to_build() {
        let bytes = opaque();
        let m = Material::parse(&bytes).unwrap();
        let p = plan(&m, AlphaMode::AlphaTest).unwrap();
        let c = &p.color;
        assert_eq!((c.slot, c.texture.as_deref(), c.formats, c.reference), ("g_tColor", Some("materials/test/a.vtex"), &["BC7"][..], Some(0.5)));
        assert_eq!((c.packing.rgb_mip, c.packing.alpha_mip), (MipFilter::AlphaWeighted, Some(MipFilter::PreserveCoverage)));
        assert!(c.packing.alpha_is_opacity());
        assert!(c.toolkit_builds_mips(256, 64));
        // Alpha-weighted and coverage-preserving mips need power-of-two sides.
        assert!(!c.toolkit_builds_mips(300, 64) && !c.toolkit_builds_mips(64, 0));
        let metal = p.metalness.as_ref().unwrap();
        assert_eq!(
            (metal.slot, metal.channel, metal.color_space, metal.format, metal.mip, metal.size, metal.from, metal.zero_texture),
            ("g_tMetalness", ColorChannel::R, ColorSpace::Linear, "ATI1N", MipFilter::Box, SizeRule::ColorTexture, "TextureMetalness1", DEFAULT_METAL)
        );
        assert!(metal.toolkit_builds());
        let t = plan(&m, AlphaMode::Translucent).unwrap();
        assert_eq!((t.color.packing.alpha_mip, t.color.reference), (Some(MipFilter::Box), None));
        assert!(t.color.toolkit_builds_mips(256, 256) && !t.color.toolkit_builds_mips(255, 256));
        let boxed = ColorTexturePlan { packing: Packing { rgb_mip: MipFilter::Box, alpha_mip: None, ..t.color.packing }, ..t.color.clone() };
        assert!(boxed.toolkit_builds_mips(300, 100));
        // The material's own reference is the one the cut-out is tested at.
        let bytes = Mat { ints: vec![("F_SELF_ILLUM", 1)], ..Mat::sample() }.build();
        assert_eq!(plan(&Material::parse(&bytes).unwrap(), AlphaMode::AlphaTest).unwrap().color.reference, Some(0.25));
        for f in [MipFilter::Box, MipFilter::AlphaWeighted, MipFilter::PreserveCoverage] {
            assert_eq!(MipFilter::from_name(f.name()), Some(f));
        }
        // The game's zero metalness stands in for a built texture.
        let mut e = m.clone();
        p.apply(&mut e, Some(DEFAULT_METAL)).unwrap();
        assert_eq!(e.get(Kind::Texture, "g_tMetalness"), Some(Value::Texture(DEFAULT_METAL)));
    }

    #[test]
    fn a_plans_mip_filters_are_what_s2_texture_builds() {
        use s2_texture::MipFilters;
        let bytes = opaque();
        let m = Material::parse(&bytes).unwrap();
        assert_eq!(plan(&m, AlphaMode::AlphaTest).unwrap().color.packing.texture_filters(), Some(MipFilters::ALPHA_TEST));
        assert_eq!(plan(&m, AlphaMode::Translucent).unwrap().color.packing.texture_filters(), Some(MipFilters::TRANSLUCENT));
        let boxed = Packing { rgb_from: "TextureColor", rgb_mip: MipFilter::Box, alpha_from: None, alpha_mip: None };
        assert_eq!(boxed.texture_filters(), Some(MipFilters::BOX));
        assert_eq!(Packing { alpha_mip: Some(MipFilter::Box), ..boxed }.texture_filters(), Some(MipFilters::BOX));
        // A filter on the other channel has no s2-texture form.
        assert_eq!(Packing { rgb_mip: MipFilter::PreserveCoverage, ..boxed }.texture_filters(), None);
        assert_eq!(Packing { alpha_mip: Some(MipFilter::AlphaWeighted), ..boxed }.texture_filters(), None);
    }

    #[test]
    fn depth_prepass_is_an_option_for_translucency() {
        let bytes = opaque();
        let m = Material::parse(&bytes).unwrap();
        let prepass = Edit::SetInt { name: "F_WRITE_DEPTH_BEFORE_ALPHA_BLENDING", value: 1 };
        assert!(!plan(&m, AlphaMode::Translucent).unwrap().edits.contains(&prepass));
        let p = plan_with(&m, AlphaMode::Translucent, PlanOptions::new().depth_prepass(true)).unwrap();
        assert_eq!(p.edits[..2], [Edit::SetInt { name: "F_TRANSLUCENT", value: 1 }, prepass]);
        let mut e = m.clone();
        p.apply(&mut e, Some(DEFAULT_METAL)).unwrap();
        assert_eq!(e.get(Kind::Int, "F_WRITE_DEPTH_BEFORE_ALPHA_BLENDING"), Some(Value::Int(1)));
        assert!(matches!(plan_with(&m, AlphaMode::AlphaTest, PlanOptions::new().depth_prepass(true)), Err(Error::Alpha(_))));
    }

    #[test]
    fn notes_for_a_shared_colour_texture_and_a_kept_metalness() {
        let bytes = opaque();
        let m = Material::parse(&bytes).unwrap();
        let other_bytes = Mat::sample().build();
        let other = Material::parse(&other_bytes).unwrap();
        let mut users = TextureUsers::new();
        users.add("materials/test/one.vmat", &m);
        assert!(plan_with(&m, AlphaMode::AlphaTest, PlanOptions::new().users(&users, "materials/test/one.vmat")).unwrap().notes.is_empty());
        users.add("materials/test/two.vmat", &other);
        assert_eq!(users.users("MATERIALS/test/a.vtex"), ["materials/test/one.vmat", "materials/test/two.vmat"]);
        let p = plan_with(&m, AlphaMode::AlphaTest, PlanOptions::new().users(&users, "materials/test/one.vmat")).unwrap();
        assert_eq!(p.notes, [PlanNote::SharedColorTexture { texture: "materials/test/a.vtex".into(), users: vec!["materials/test/two.vmat".into()] }]);
        // An opaque material that already names g_tMetalness keeps it.
        let bytes = Mat {
            ints: vec![("F_SELF_ILLUM", 1)],
            floats: vec![],
            textures: vec![("g_tColor", "materials/test/a.vtex"), ("g_tMetalness", "materials/test/m.vtex")],
            ..Mat::sample()
        }
        .build();
        let m = Material::parse(&bytes).unwrap();
        let p = plan(&m, AlphaMode::AlphaTest).unwrap();
        assert_eq!(p.notes, [PlanNote::KeepsMetalness { texture: "materials/test/m.vtex".into() }]);
        assert!(p.metalness.is_none() && !p.edits.iter().any(|e| matches!(e, Edit::SetMetalnessTexture { .. })));
    }
}
