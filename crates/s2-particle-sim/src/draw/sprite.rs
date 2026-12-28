use super::{Batch, DrawList, RendererSettings, SpriteRecord};
use crate::math::{truncate, Vec3};

/// How a pixel joins what is behind it (`m_nOutputBlendMode`).
///
/// The game draws sprites, ropes and trails into two pictures, which counts where something refracts: the scene, and a layer
/// that is laid over it after the refracting things, by `layer + scene * (1 - the layer's alpha)`. A pixel goes to the layer
/// where nothing refracts in front of it: where the mask of [`Refraction`], with its lowest bit cleared, is less than the
/// pixel's depth, which is greater when nearer. The others go to the scene and are bent with it, as the picture that is
/// bent is a copy of the scene alone. [`Mod2x`](BlendMode::Mod2x) goes to the scene everywhere, and
/// [`Lighten`](BlendMode::Lighten) is a maximum within the picture it goes to.
///
/// Only one part of that was seen in pictures of the running game (build 6916): `Mod2x` lies under all the others, also with
/// nothing in view that refracts. The rest was read from the shader and the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum BlendMode {
    #[default]
    Alpha,
    Add,
    BlendAdd,
    HalfBlendAdd,
    NegHalfBlendAdd,
    Mod2x,
    Lighten,
}

/// Which way a sprite faces (`m_nOrientationType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Orientation {
    #[default]
    ScreenAligned,
    ScreenZAligned,
    WorldZAligned,
    ParticleNormal,
    ScreenAlignToNormal,
    Full3Axis,
}

/// The order inside a renderer (`m_nSortMethod`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Sort {
    /// Far to near.
    #[default]
    Nearest,
    /// Storage order: records are in creation order.
    CreationTime,
}

/// What runs a sprite sheet (`m_nAnimationType`). The caller applies it: the records have the plain age, and as they are one
/// for each particle in the order of [`Sim::particles`](crate::Sim::particles), the lifetime and the frame are there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Animation {
    #[default]
    FixedRate,
    /// By the age over [`Attribute::LIFETIME`](crate::Attribute::LIFETIME).
    FitLifetime,
    /// By [`Attribute::MANUAL_ANIMATION_FRAME`](crate::Attribute::MANUAL_ANIMATION_FRAME), at a rate of 1.
    ManualFrames,
}

/// Soft edges against the scene (`m_nFeatheringMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Feathering {
    #[default]
    Off,
    Optional,
    Required,
}

/// What a number is multiplied by for each particle (`SpriteCardPerParticleScale_t`), worked out from its record:
///
/// - 0: nothing.
/// - 1: age + 1. 2: age * the renderer's `animation_rate` + 1.
/// - 3: extra1. 4: extra2. 5: the colour's alpha. 6: the record's radius. 7: roll. 8: yaw. 9: pitch.
/// - 10: h. 11: 2 * (h - 0.5). 12: age * h + 1. 13: 2 * (h - 0.5) * age + sign(h - 0.5).
///
/// h is `fract(random * k)`, where k is another number for each use: see [`FactorSeeds`](super::FactorSeeds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Factor(pub u8);

/// The factors of a texture entry's [`TextureParams`].
///
/// With a sheet only the rotation's counts, and for such an entry the rotation is no angle: it is a factor on the
/// animation's rate, 1 when it comes to 0 (`2CEB2E`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct TextureFactors {
    /// For kinds 0 to 2 a factor on the blend; for 3 and 4 a second one on the distortion, and the blend stays (`2C985C`).
    pub blend: Factor,
    /// Of both directions.
    pub scale: Factor,
    pub offset: [Factor; 2],
    pub rotation: Factor,
    /// Only for kinds 1 and 4.
    pub zoom: Factor,
    /// Only for kinds 3 and 4.
    pub distortion: Factor,
}

/// Cuts a texture by its alpha, at another height for each particle.
///
/// With a the texture's alpha after [`SpriteParams::alpha_to_zero`] and `alpha_to_one`, soft =
/// [`SpriteParams::alpha_softness`], low = 1 - `reference`, m = 1 if `opaque_texture` and else a, the alpha is
/// `m * saturate((a - low) / soft)`. With a `window` soft is halved first, and the alpha is at most
/// `m * saturate((window + low - a) / soft)`. A soft of 0 makes a hard edge. Then it is times the particle's alpha, unless
/// `opaque_particle` (`2CB730` and the shader).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct AlphaReference {
    /// Never 0.
    pub reference: Factor,
    /// 0 for none.
    pub window: Factor,
    pub opaque_texture: bool,
    pub opaque_particle: bool,
}

/// Paints one colour over a band of the textures' alpha (`m_bOutline`, `2D22F0` and the shader).
///
/// With a the alpha of the textures as mixed, before [`SpriteParams::alpha_to_zero`] and `alpha_to_one` and before the
/// particle's, c their colour times the particle's and `smooth(x) = x * x * (3 - 2 * x)`, where `start0 <= a <= end1`:
///
/// - f = `smooth(saturate((a - start0) / (start1 - start0)))` up to `start1`, and past it
///   `smooth(saturate((a - end1) / (end0 - end1)))`. A division by 0 gives 0.
/// - c becomes `mix(c, color, f)`, and the alpha `mix(A, alpha, f)`, where A is a or what [`SoftEdges`] make of it.
///
/// What follows is as without it: desaturation, `overbright`, `alpha_to_zero` and `alpha_to_one`, the particle's alpha, light,
/// `add_self` and the blend mode. So the particle's colour does not tint it, except with [`BlendMode::Mod2x`], which multiplies
/// by that colour late.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Outline {
    /// `m_OutlineColor`, made linear.
    pub color: Vec3,
    /// `m_nOutlineAlpha`, from 0 to 1.
    pub alpha: f32,
    pub start0: f32,
    pub start1: f32,
    pub end0: f32,
    pub end1: f32,
}

/// Makes the edge of a texture steeper (`m_bDistanceAlpha` with `m_bSoftEdges`, `2D22F0` and the shader).
///
/// Where `end < start`, the textures' alpha a becomes `smoothstep(end, start, a)`, before [`SpriteParams::alpha_to_zero`] and
/// `alpha_to_one`; otherwise it stays. The band of an [`Outline`] goes by the alpha before this.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SoftEdges {
    /// `m_flEdgeSoftnessStart`.
    pub start: f32,
    /// `m_flEdgeSoftnessEnd`.
    pub end: f32,
}

/// One enabled entry of `m_vecTexturesInput` that has a colour. The first is the base, the others are layers over it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SpriteTexture {
    /// The texture's name, `None` for an empty handle or a gradient.
    pub name: Option<String>,
    /// Stands for the texture where the file replaces it by a gradient: 64 RGBA texels in one row, stored as sRGB,
    /// without smaller sizes.
    pub gradient: Option<Box<[[u8; 4]; 64]>>,
    /// `SpriteCardTextureType_t`, how the texture is read; `uv` is the one [`TextureParams`] gives, `rgb` the colour of
    /// the layers below.
    /// - 0: a plain sample.
    /// - 1: two samples that grow and fade over, by `zoom`.
    /// - 2: a table of colours: `rgb` becomes the texel at u = (lum709(srgb(rgb)) + offset u) / scale u,
    ///   v = offset v / scale v.
    /// - 3: bends the base texture, which is sampled again at uv - d * 0.125 * `distortion` * a, where
    ///   d = 2 * srgb(rg) - 1 of this one's sample.
    /// - 4: the same with the sample of 1.
    pub kind: i64,
    /// `SpriteCardTextureChannel_t`; 1 is RGBA.
    pub channels: i64,
    /// `ParticleTextureLayerBlendType_t`; 0 is multiply.
    pub blend_mode: i64,
    /// Adds `fract(random * randomize)` of [`FactorSeeds`](super::FactorSeeds) to the texture's place.
    pub randomize_offsets: bool,
    pub clamp_uvs: bool,
    pub factors: TextureFactors,
}

/// A texture of normals (`2C88D0`, `2D38B0` and the shader).
///
/// A sprite that has one is drawn by other programs, lit or not and in every [`BlendMode`]. After the textures, the tint,
/// `overbright`, the hue and the desaturation its colour is `rgb * (light * diffuse + self_illum)`, where a `diffuse` of 0
/// leaves `rgb * self_illum`. Nothing is times 1 + `add_self`, and [`BlendMode::Mod2x`] has this colour, held to 0 to 1, in place of
/// its mix with grey by the alpha.
///
/// Where [`SpriteBatch::lit`], each pixel is lit by the normal `unit(right * n.x * s + up * n.y * s + cross(right, up) * n.z)`,
/// where n is `2 * rgb - 1` of the linear texel, s the strength, and right and up the quad's own axes after its angles, towards
/// growing u and falling v. It lies as the base texture does; with a sheet of its own it shows that one's frame for the
/// same sequence number and time.
///
/// Without a sheet it is not shown whole. The game takes the place of the last texture before it that has a sheet, in that
/// one's first sequence and at the sprite's own time (`2CDDF0`, and `2EA70` of `rendersystemdx11.dll`). If none has, it takes
/// the first sequence of whichever sheet was loaded first since the game started, which no file says.
///
/// A sprite with one does not refract: a rule of the shader turns `F_REFRACT` off, also for the materials that renderers make
/// (`A5E80` of `materialsystem2.dll`). With `m_bRefract` its textures are read as they are stored all the same, not as sRGB.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct NormalMap {
    /// Empty with a gradient.
    pub texture: String,
    /// Stands for the texture: 64 RGBA texels in one row, not sRGB, blended between texels (`2CD270`).
    pub gradient: Option<Box<[[u8; 4]; 64]>>,
    /// `m_flBumpStrength`.
    pub strength: f32,
}

/// A texture of how a sheet's picture moves between two frames (`2C8160`, `2CB730` and the shader).
///
/// The first two of [`SpriteSettings::textures`] move by it, later ones do not. With t the part of the way from a texture's
/// own frame a to its frame b, and m as 2 times this texture minus 1, its green across and its alpha down, stored and not
/// sRGB, frame a is read at its place minus `m(a) * strength * t` and frame b at its place plus `m(b) * strength * (1 - t)`.
/// The two textures share both m and the strength, but each has its own t. The frames are blended as without it: without
/// [`SpriteSettings::blend_frames`] only frame a shows, and it moves all the same.
///
/// `strength` is the distance in the file of this texture, a signed number, times [`SpriteParams::motion_scale`] over the
/// width and height of all of the first texture. Without a first texture nothing moves.
///
/// It has a sheet of its own and shows that one's two frames for the same sequence number and time, at the place in a frame
/// that the first texture has, with that one's offset and scale. A texture without a sheet does not move. Where only the
/// second has one, the shader leaves open what it moves by.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct MotionVectors {
    pub texture: String,
}

/// Shows the picture behind the particle, bent by its textures (`2C88D0`, `2D1AE0` and the shader).
///
/// With p the textures as mixed, before the tint, and a their alpha before [`SpriteParams::alpha_to_zero`] and `alpha_to_one`,
/// a pixel shows the picture at its own place minus `2 * (p.rg - 0.5) * a * refract_amount`, in widths and heights of the
/// view, to the right and down. That colour is times the particle's, and takes the place of the textures' colour: hue,
/// desaturation, `overbright`, `add_self`, the alpha and the blend mode follow as without refraction. Where
/// `g_tRefractFrontDepth` is 0 at that place, as no refracting thing is seen there, up to eight steps go back, each by an
/// eighth of what is left, and then the pixel's own place is taken. So the lookup stays inside what the refracting things
/// cover.
///
/// For the lookup that texture is a mask, not a depth to compare with: the client clears it to 0 and draws only refracting
/// things into it, where nothing opaque hides them (`644BB0` of `client.dll`). A particle writes its depth there with the lowest bit set,
/// but only in the pixels where its alpha, times the size of the blend mode's factor, is not below a blue noise. The
/// picture is shown only in pixels with that bit, so a half clear particle shows it in a part of its pixels and blends it
/// by its alpha too.
///
/// Half of the refracting programs never read the picture: they draw black with an alpha of 1 minus the brightness of the
/// colour, and drop every pixel that has the bit or where the mask holds less than the pixel's depth, 0 with it. The
/// client picks them (`D_DISCARD_IN_FRONT_OF_REFRACTIVE`) for its translucent layers (`63FA80`), and the others for the
/// layer that refracts. A refracting effect is in both, but sprites, ropes and trails leave nothing in the first, which
/// drops all their own pixels.
///
/// No light falls on it, and `diffuse` and `self_illum` do nothing: no refracting program reads them. The textures are read
/// as they are stored, not as sRGB. `m_bRefract2Passes` does nothing, as the shader has no such feature. A sprite with
/// a [`NormalMap`] has no refraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Refraction {
    /// The shift is also times the particle's alpha, and the picture is times
    /// `mix(1, tint, saturate(3 * a * the particle's alpha))` in place of the tint.
    /// Its alpha, as it is without refraction, becomes `saturate(128 * alpha)`, and it has no fog.
    pub solid: bool,
    /// `m_nRefractBlurRadius` as it is in the file. The engine holds it to 0 to 4, makes the weights of
    /// `(2 * radius + 1)^2` texels (`2CF580`) and above 0 asks for `F_REFRACT_BLUR` (`2D1AE0`). The game's sprite shader has
    /// no such feature and no program that reads the weights: it blurs nothing.
    pub blur_radius: i32,
    /// Equal weights in place of a bell curve (`m_nRefractBlurType`).
    pub blur_box: bool,
}

/// A sprite renderer's fixed settings.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct SpriteSettings {
    pub blend: BlendMode,
    pub orientation: Orientation,
    pub sort: Sort,
    pub textures: Vec<SpriteTexture>,
    /// The first enabled entry of `m_vecTexturesInput` of that kind; it is not one of `textures`.
    pub normal_map: Option<NormalMap>,
    /// The first enabled entry of its kind that has a texture, and `None` when its scales are 0; it is not one of `textures`.
    pub motion: Option<MotionVectors>,
    /// `None` without `m_bRefract`, and always with a `normal_map`.
    pub refraction: Option<Refraction>,
    /// Whether the quad shrinks to the part of the picture the base texture's sheet says is not empty (`m_nCropTextureOverride`).
    /// The base looks the same either way, but a layer without a sheet has all of its texture on the smaller quad. A strip only
    /// gets narrower, not shorter. Without a sheet it does nothing.
    pub crops: bool,
    /// Vertex colours are sRGB and become linear in the shader.
    pub gamma_correct_colors: bool,
    pub animation: Animation,
    pub animation_rate: f32,
    pub animate_in_fps: bool,
    pub blend_frames: bool,
    pub start_fade_dot: f32,
    pub end_fade_dot: f32,
    pub feathering: Feathering,
    pub disable_depth_test: bool,
    /// Drawn only where something solid stands nearer to the camera, so never over an empty background nor level with it
    /// (`m_bReverseZBuffering`). Never together with `disable_depth_test`.
    pub reverse_depth_test: bool,
    /// Whether it is drawn only into the small picture that the bloom is made of, which adds it without a threshold: it is
    /// never seen sharp (`m_bOnlyRenderInEffectsBloomPass`).
    pub only_in_glow: bool,
    pub alpha_reference: Option<AlphaReference>,
    /// `None` also with an `alpha_reference`, which turns it off.
    pub outline: Option<Outline>,
    /// As `outline`.
    pub soft_edges: Option<SoftEdges>,
    /// How far each sprite stands nearer to the camera than its record says (`28B90`): p is drawn at
    /// `p - unit(p - eye) * camera_bias`, with the radius it has.
    pub camera_bias: f32,
}

/// A sprite renderer's values for one frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct SpriteParams {
    pub self_illum: f32,
    /// 0 is unlit.
    pub diffuse: f32,
    pub overbright: f32,
    /// The colour is times 1 + this, but not with [`BlendMode::Mod2x`] or a [`NormalMap`].
    pub add_self: f32,
    /// How far a [`Refraction`] bends (`2CB730`): one value for all particles of the renderer.
    pub refract_amount: f32,
    pub desaturation: f32,
    /// Radius over camera distance, as are the next three.
    pub min_size: f32,
    pub max_size: f32,
    pub start_fade_size: f32,
    pub end_fade_size: f32,
    /// In radii.
    pub center_offset: [f32; 2],
    /// Inches towards the camera, for the depth test only.
    pub depth_bias: f32,
    pub feather_min: f32,
    pub feather_max: f32,
    pub feather_filter: f32,
    pub alpha_to_zero: f32,
    pub alpha_to_one: f32,
    /// For [`AlphaReference`].
    pub alpha_softness: f32,
    /// For [`MotionVectors`], across and down.
    pub motion_scale: [f32; 2],
    /// Changes the textures' colour times the particle's, before the desaturation: the hue goes on by the first, where 1 is a
    /// full turn, the saturation is times 1 + the second and the value times 1 + the third, each at most 1. The colour is
    /// divided by its largest part first, where that is above 1, and gets it back after. The place of
    /// `m_nHSVShiftControlPoint`, 0 without one.
    pub hsv_shift: Vec3,
}

/// A texture entry's values for one frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct TextureParams {
    pub blend: f32,
    pub scale: [f32; 2],
    pub offset: [f32; 2],
    /// Degrees; see [`TextureFactors`] for a texture with a sheet.
    pub rotation: f32,
    pub zoom: f32,
    pub distortion: f32,
}

/// What one sprite renderer draws in a frame.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct SpriteBatch {
    /// The renderer's position in `m_Renderers`; its settings come from [`crate::Program::renderers`].
    pub renderer: usize,
    pub params: SpriteParams,
    /// Whether the light of the scene falls on it: times `diffuse`, before `self_illum` is added. [`BlendMode::Mod2x`] has
    /// none, unless with a [`NormalMap`], and a [`Refraction`] has none.
    pub lit: bool,
    /// One per entry of [`SpriteSettings::textures`].
    pub textures: Vec<TextureParams>,
    /// Whether the sequence numbers are places in the sheet already (`m_bSequenceNumbersAreRawSequenceIndices`).
    pub raw_sequences: bool,
    /// In storage order: the page sorts by its own camera.
    pub records: Vec<SpriteRecord>,
}

impl SpriteBatch {
    /// Replaces every sequence number by what the texture's sheet has at it, 0 past its end and below 0 (`2D5478`,
    /// `291CD`). Leave the numbers alone when the texture has no sheet. With `raw_sequences` only those past the end change.
    pub fn map_sequences(&mut self, sheet: &[i32]) {
        let raw: Vec<i32> = if self.raw_sequences { (0..sheet.len() as i32).collect() } else { Vec::new() };
        let sheet = if self.raw_sequences { &raw } else { sheet };
        for r in &mut self.records {
            place_in_sheet(sheet, [&mut r.sequence, &mut r.sequence1]);
        }
    }

    /// Appends every record, 76 bytes each.
    pub fn write(&self, out: &mut Vec<u8>) {
        self.records.iter().for_each(|r| r.write(out));
    }
}

impl Batch for SpriteBatch {
    type Settings = SpriteSettings;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.sprites
    }

    fn reset(&mut self, renderer: usize, _particles: usize) {
        self.renderer = renderer;
        self.params = SpriteParams::default();
        self.lit = false;
        self.raw_sequences = false;
        self.textures.clear();
        self.records.clear();
    }
}

impl From<SpriteSettings> for RendererSettings {
    fn from(s: SpriteSettings) -> Self {
        RendererSettings::Sprite(s)
    }
}

pub(super) fn place_in_sheet<const N: usize>(sheet: &[i32], numbers: [&mut f32; N]) {
    for v in numbers {
        *v = usize::try_from(truncate(*v)).ok().and_then(|i| sheet.get(i)).map_or(0, |n| *n.max(&0)) as f32;
    }
}
