use super::{Batch, DrawList, RendererSettings, SpriteRecord};
use crate::math::truncate;

/// How a pixel joins what is behind it (`m_nOutputBlendMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendMode {
    Alpha,
    Add,
    BlendAdd,
    HalfBlendAdd,
    NegHalfBlendAdd,
    Mod2x,
    Lighten,
}

/// Which way a sprite faces (`m_nOrientationType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    ScreenAligned,
    ScreenZAligned,
    WorldZAligned,
    ParticleNormal,
    ScreenAlignToNormal,
    Full3Axis,
}

/// The order inside a renderer (`m_nSortMethod`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// Far to near.
    Nearest,
    /// Storage order: records are in creation order.
    CreationTime,
}

/// What runs a sprite sheet (`m_nAnimationType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Animation {
    FixedRate,
    FitLifetime,
    ManualFrames,
}

/// Soft edges against the scene (`m_nFeatheringMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feathering {
    Off,
    Optional,
    Required,
}

/// One enabled entry of `m_vecTexturesInput`. The first is the base, the others are layers over it.
#[derive(Debug, Clone, PartialEq)]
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
    pub randomize_offsets: bool,
    pub clamp_uvs: bool,
}

/// A sprite renderer's fixed settings.
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteSettings {
    pub blend: BlendMode,
    pub orientation: Orientation,
    pub sort: Sort,
    pub textures: Vec<SpriteTexture>,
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
}

/// A sprite renderer's values for one frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SpriteParams {
    pub self_illum: f32,
    /// 0 is unlit.
    pub diffuse: f32,
    pub overbright: f32,
    pub add_self: f32,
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
}

/// A texture entry's values for one frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextureParams {
    pub blend: f32,
    pub scale: [f32; 2],
    pub offset: [f32; 2],
    pub rotation: f32,
    pub zoom: f32,
    pub distortion: f32,
}

/// What one sprite renderer draws in a frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpriteBatch {
    /// The renderer's position in `m_Renderers`; its settings come from [`crate::Program::renderers`].
    pub renderer: usize,
    pub params: SpriteParams,
    /// Whether the light of the scene falls on it: times `diffuse`, before `self_illum` is added.
    pub lit: bool,
    /// One per entry of [`SpriteSettings::textures`].
    pub textures: Vec<TextureParams>,
    /// In storage order: the page sorts by its own camera.
    pub records: Vec<SpriteRecord>,
}

impl SpriteBatch {
    /// Replaces every sequence number by what the texture's sheet has at it, 0 past its end and below 0 (`2D5478`,
    /// `291CD`). Leave the numbers alone when the texture has no sheet.
    pub fn map_sequences(&mut self, sheet: &[i32]) {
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
        self.textures.clear();
        self.records.clear();
    }
}

impl From<SpriteSettings> for RendererSettings {
    fn from(s: SpriteSettings) -> Self {
        RendererSettings::Sprite(s)
    }
}

pub(super) fn place_in_sheet(sheet: &[i32], numbers: [&mut f32; 2]) {
    for v in numbers {
        *v = usize::try_from(truncate(*v)).ok().and_then(|i| sheet.get(i)).map_or(0, |n| *n.max(&0)) as f32;
    }
}
