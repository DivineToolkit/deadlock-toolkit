use super::{
    put, AlphaReference, Batch, BlendMode, DrawList, Feathering, Orientation, Refraction, RendererSettings, Sort, SpriteParams, SpriteSettings, SpriteTexture,
    TextureParams,
};
use crate::math::Vec3;

/// Bytes of one encoded segment.
pub const STRIP_LEN: usize = 148;

/// One end of the middle span of a strip's segment, or a point beyond it that only bends the curve.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct StripPoint {
    pub position: Vec3,
    /// Half the width.
    pub radius: f32,
}

/// One segment of a rope or a trail, in the layout of the engine's instance buffer (`33BB20`, `3339A0`).
///
/// It is drawn from `points[1]` to `points[2]`. With t from 0 to 1 the place and the radius follow the uniform Catmull-Rom
/// curve of all four points; the linear colours and `v` go straight from the first of their two to the second. At x from -1
/// to 1 across it, a corner is at `place + x * radius * unit(cross(the curve's direction, facing))`, where facing goes to the
/// camera, or is what [`StripSettings::orientation`] says.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct StripRecord {
    /// As in a [sprite's record](super::SpriteRecord); always 0 for a rope.
    pub random: f32,
    pub extra1: f32,
    /// Seconds: a trail's particle's, a rope's system's. The caller applies the [animation type](super::Animation).
    pub age: f32,
    pub extra2: f32,
    /// 0 for a rope.
    pub sequence: f32,
    /// Always 0.
    pub sequence1: f32,
    /// Where the texture is along a rope, before [`StripBatch::v`]; 0 for a trail.
    pub v: [f32; 2],
    /// sRGB red, green, blue and linear alpha.
    pub colors: [[u8; 4]; 2],
    pub points: [StripPoint; 4],
    /// The three angles are 0 for a trail.
    pub roll: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// What is cut off the texture, of 255: a trail's `m_nHorizCropField` and `m_nVertCropField`.
    pub crop: [u8; 2],
    /// Which way the texture lies, across and along: u is `0.5 + 0.5 * x * way * kept` and v, where the records' `v` is not
    /// used, `0.5 - 0.5 * (2 * t - 1) * way * kept`, with way = `upright / 255 * 2 - 1` and kept = `1 - crop / 255`. A trail
    /// has 255; with `m_bFlipUVBasedOnPitchYaw` 0 across from a yaw of pi on, and 0 along from such a pitch (`34DDA0`). A
    /// rope always has 0, so its u is mirrored against a trail's.
    pub upright: [u8; 2],
    /// Only for the orientations by normal.
    pub normals: [Vec3; 2],
}

impl StripRecord {
    /// Little-endian, `STRIP_LEN` bytes: random 0, extra1 4, age 8, extra2 12, sequence 16, sequence1 20, first v 24,
    /// zero 28, first colour 32, four points of position and radius 36, second v 100, roll 104, yaw 108, pitch 112,
    /// second colour 116, crop 120, upright 122, normals 124 and 136.
    pub fn write(&self, out: &mut Vec<u8>) {
        put(out, &[self.random, self.extra1, self.age, self.extra2, self.sequence, self.sequence1, self.v[0], 0.0]);
        out.extend(self.colors[0]);
        for p in &self.points {
            put(out, &p.position);
            put(out, &[p.radius]);
        }
        put(out, &[self.v[1], self.roll, self.yaw, self.pitch]);
        out.extend(self.colors[1]);
        out.extend(self.crop);
        out.extend(self.upright);
        self.normals.iter().for_each(|n| put(out, n));
    }
}

/// Which way the texture runs along a strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum StripTexture {
    /// By the records' `v`, over the whole rope. With a sheet each segment has all of its frame, by `upright`.
    #[default]
    Along,
    /// Each segment has all of it, by `upright`: from 0 at a trail's head, the second point, to 1 at its tail.
    HeadToTail,
}

/// A rope or trail renderer's fixed settings. What a sprite renderer has too means the same.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct StripSettings {
    pub blend: BlendMode,
    /// Which way the width goes: across the curve and the camera's direction, or the world's up, or the normals.
    pub orientation: Orientation,
    /// [`Sort::CreationTime`] for ropes, [`Sort::Nearest`] for trails, whatever the file says.
    pub sort: Sort,
    /// Without a map of normals the file may have: the game draws the strip as if that entry were not there. Neither
    /// renderer asks for the shader's feature (`2DF990`, `2E3740`), and no program of the shader has it with strips.
    pub textures: Vec<SpriteTexture>,
    pub refraction: Option<Refraction>,
    /// See [`SpriteSettings::crops`].
    pub crops: bool,
    pub gamma_correct_colors: bool,
    pub animation: super::Animation,
    pub animation_rate: f32,
    pub animate_in_fps: bool,
    pub blend_frames: bool,
    /// Unlike a sprite, a strip fades in every orientation, by the angle between the view and its own direction: the alpha
    /// is times `1 - smoothstep(start, end, |dot(d, unit(camera - q))|)`, from the first of two such values to the second.
    /// d and q are unit(p0 - p1) and p0, then unit(p1 - p2) and p1; with [`Orientation::ParticleNormal`] d is the normal.
    pub start_fade_dot: f32,
    pub end_fade_dot: f32,
    pub feathering: Feathering,
    pub disable_depth_test: bool,
    /// See [`SpriteSettings::reverse_depth_test`].
    pub reverse_depth_test: bool,
    /// Whether it is drawn only into the small picture that the bloom is made of, which adds it without a threshold: it is
    /// never seen sharp (`m_bOnlyRenderInEffectsBloomPass`).
    pub only_in_glow: bool,
    /// Without it the shader interpolates u * radius and radius and divides them, which keeps a taper from bending the
    /// texture; with it u goes straight over each triangle.
    pub alpha_reference: Option<AlphaReference>,
    /// Whether the size limits and fades of [`SpriteParams`] apply (`m_bEnableFadingAndClamping`).
    pub limits_size: bool,
    pub clamp_v: bool,
    pub texture: StripTexture,
    /// The least and most steps of a segment's curve (`2E1FA0`). Between them it has
    /// `sqrt(min(size, 1)) * 1024 / particles * step_scale * 0.1`, cut to a whole number and then raised to a power of two,
    /// where size is the radius of the system's box times the focal length over its distance. A trail is straight.
    pub steps: [i32; 2],
    pub step_scale: f32,
}

impl StripSettings {
    /// What a strip has of the common fields, without a curve or limits.
    pub fn new(look: &SpriteSettings, sort: Sort, texture: StripTexture) -> StripSettings {
        StripSettings {
            blend: look.blend,
            orientation: look.orientation,
            sort,
            textures: look.textures.clone(),
            refraction: look.refraction,
            crops: look.crops,
            gamma_correct_colors: look.gamma_correct_colors,
            animation: look.animation,
            animation_rate: look.animation_rate,
            animate_in_fps: look.animate_in_fps,
            blend_frames: look.blend_frames,
            start_fade_dot: look.start_fade_dot,
            end_fade_dot: look.end_fade_dot,
            feathering: look.feathering,
            disable_depth_test: look.disable_depth_test,
            reverse_depth_test: look.reverse_depth_test,
            only_in_glow: look.only_in_glow,
            alpha_reference: look.alpha_reference,
            limits_size: false,
            clamp_v: false,
            texture,
            steps: [1, 1],
            step_scale: 1.0,
        }
    }
}

/// What one rope or trail renderer draws in a frame.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct StripBatch {
    /// The renderer's position in `m_Renderers`; its settings come from [`crate::Program::renderers`].
    pub renderer: usize,
    /// As a sprite renderer's; the engine's strip programs have no use for the centre's offset, so it is 0.
    pub params: SpriteParams,
    /// Particles of the system, for the number of steps.
    pub particles: usize,
    /// Added to the records' `v`, and then a factor on it.
    pub v: [f32; 2],
    pub lit: bool,
    /// One per entry of [`StripSettings::textures`].
    pub textures: Vec<TextureParams>,
    /// A rope's are drawn as they are, trails far to near.
    pub records: Vec<StripRecord>,
}

impl StripBatch {
    /// The same as [`SpriteBatch::map_sequences`](super::SpriteBatch::map_sequences), for the first number only: the engine
    /// leaves the second at 0.
    pub fn map_sequences(&mut self, sheet: &[i32]) {
        for r in &mut self.records {
            super::sprite::place_in_sheet(sheet, [&mut r.sequence]);
        }
    }

    /// Appends every record, 148 bytes each.
    pub fn write(&self, out: &mut Vec<u8>) {
        self.records.iter().for_each(|r| r.write(out));
    }
}

impl Batch for StripBatch {
    type Settings = StripSettings;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.strips
    }

    fn reset(&mut self, renderer: usize, particles: usize) {
        self.renderer = renderer;
        self.particles = particles;
        self.params = SpriteParams::default();
        self.v = [0.0, 1.0];
        self.lit = false;
        self.textures.clear();
        self.records.clear();
    }
}

impl From<StripSettings> for RendererSettings {
    fn from(s: StripSettings) -> Self {
        RendererSettings::Strip(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 33BB20, 3339A0
    #[test]
    fn the_layout_is_the_engine_s() {
        let point = |n: f32| StripPoint { position: [n, n + 1.0, n + 2.0], radius: n + 3.0 };
        let r = StripRecord {
            random: 1.0,
            extra1: 2.0,
            age: 3.0,
            extra2: 4.0,
            sequence: 5.0,
            sequence1: 6.0,
            v: [7.0, 8.0],
            colors: [[1, 2, 3, 4], [5, 6, 7, 8]],
            points: [10.0, 20.0, 30.0, 40.0].map(point),
            roll: 50.0,
            yaw: 51.0,
            pitch: 52.0,
            crop: [9, 10],
            upright: [0, 255],
            normals: [[60.0, 61.0, 62.0], [63.0, 64.0, 65.0]],
        };
        let mut b = Vec::new();
        r.write(&mut b);
        assert_eq!(b.len(), STRIP_LEN);
        let f = |at: usize| f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        assert_eq!([0, 4, 8, 12, 16, 20, 24, 28].map(f), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 0.0]);
        assert_eq!([36, 40, 44, 48, 52, 64, 68, 80, 84, 96].map(f), [10.0, 11.0, 12.0, 13.0, 20.0, 23.0, 30.0, 33.0, 40.0, 43.0]);
        assert_eq!([100, 104, 108, 112].map(f), [8.0, 50.0, 51.0, 52.0]);
        assert_eq!([&b[32..36], &b[116..120], &b[120..124]], [[1, 2, 3, 4], [5, 6, 7, 8], [9, 10, 0, 255]]);
        assert_eq!([124, 128, 132, 136, 140, 144].map(f), [60.0, 61.0, 62.0, 63.0, 64.0, 65.0]);
    }
}
