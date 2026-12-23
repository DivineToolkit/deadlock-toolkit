use super::{BlendMode, Feathering, Orientation, Sort, SpriteParams, SpriteTexture, TextureParams};
use crate::math::Vec3;

/// Bytes of one encoded segment.
pub const STRIP_LEN: usize = 148;

/// One end of the middle span of a strip's segment, or a point beyond it that only bends the curve.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StripPoint {
    pub position: Vec3,
    /// Half the width.
    pub radius: f32,
}

/// One segment of a rope or a trail, in the layout of the engine's instance buffer (`33BB20`, `3339A0`).
///
/// It is drawn from `points[1]` to `points[2]`, along the Catmull-Rom curve of all four: with t from 0 to 1 the place, the
/// radius, the colours and `v` all go from the first of their two to the second.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StripRecord {
    /// As in a [sprite's record](super::SpriteRecord); always 0 for a rope.
    pub random: f32,
    pub extra1: f32,
    /// A trail's particle's, a rope's system's.
    pub age: f32,
    pub extra2: f32,
    pub sequence: f32,
    pub sequence1: f32,
    /// Where the texture is along the strip, before [`StripBatch::v`].
    pub v: [f32; 2],
    /// sRGB red, green, blue and linear alpha.
    pub colors: [[u8; 4]; 2],
    pub points: [StripPoint; 4],
    pub roll: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// A trail's `m_nHorizCropField` and `m_nVertCropField`.
    pub crop: [u8; 2],
    /// For `m_bFlipUVBasedOnPitchYaw`: 0 mirrors a trail's texture, 255 does not. A rope has 0 and is not mirrored.
    pub upright: [u8; 2],
    /// Only for the orientations by normal.
    pub normals: [Vec3; 2],
}

impl StripRecord {
    /// Little-endian, `STRIP_LEN` bytes: random 0, extra1 4, age 8, extra2 12, sequence 16, sequence1 20, first v 24,
    /// zero 28, first colour 32, four points of position and radius 36, second v 100, roll 104, yaw 108, pitch 112,
    /// second colour 116, crop 120, upright 122, normals 124 and 136.
    pub fn write(&self, out: &mut Vec<u8>) {
        let put = |out: &mut Vec<u8>, v: &[f32]| v.iter().for_each(|v| out.extend(v.to_le_bytes()));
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripTexture {
    /// By the records' `v`: over the whole rope.
    Along,
    /// From 1 to 0 on every segment: trails, whose second point is the head. The records' `v` is 0.
    HeadToTail,
}

/// A rope or trail renderer's fixed settings. What a sprite renderer has too means the same.
#[derive(Debug, Clone, PartialEq)]
pub struct StripSettings {
    pub blend: BlendMode,
    /// Which way the width goes: across the curve and the camera's direction, or the world's up, or the normals.
    pub orientation: Orientation,
    /// Ropes keep their order whatever this is.
    pub sort: Sort,
    pub textures: Vec<SpriteTexture>,
    pub gamma_correct_colors: bool,
    pub animation: super::Animation,
    pub animation_rate: f32,
    pub animate_in_fps: bool,
    pub blend_frames: bool,
    pub start_fade_dot: f32,
    pub end_fade_dot: f32,
    pub feathering: Feathering,
    pub disable_depth_test: bool,
    /// Whether the size limits and fades of [`SpriteParams`] apply (`m_bEnableFadingAndClamping`).
    pub limits_size: bool,
    pub clamp_v: bool,
    pub texture: StripTexture,
    /// The least and most steps of a segment's curve, and the factor on the number that the size on screen asks for.
    pub steps: [i32; 2],
    pub step_scale: f32,
}

/// What one rope or trail renderer draws in a frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StripBatch {
    /// The renderer's position in `m_Renderers`; its settings come from [`crate::Program::renderers`].
    pub renderer: usize,
    /// As a sprite renderer's; the centre's offset stays 0.
    pub params: SpriteParams,
    /// Added to the records' `v`, and then a factor on it.
    pub v: [f32; 2],
    pub lit: bool,
    /// One per entry of [`StripSettings::textures`].
    pub textures: Vec<TextureParams>,
    /// In drawing order for a rope, in storage order for trails.
    pub records: Vec<StripRecord>,
}

impl StripBatch {
    /// The same as [`SpriteBatch::map_sequences`](super::SpriteBatch::map_sequences).
    pub fn map_sequences(&mut self, sheet: &[i32]) {
        for r in &mut self.records {
            super::sprite::place_in_sheet(sheet, [&mut r.sequence, &mut r.sequence1]);
        }
    }

    pub(crate) fn reset(&mut self, renderer: usize) {
        self.renderer = renderer;
        self.params = SpriteParams::default();
        self.v = [0.0, 1.0];
        self.lit = false;
        self.textures.clear();
        self.records.clear();
    }

    /// Appends every record, 148 bytes each.
    pub fn write(&self, out: &mut Vec<u8>) {
        self.records.iter().for_each(|r| r.write(out));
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
