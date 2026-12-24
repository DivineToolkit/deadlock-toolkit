use super::{put, Batch, DrawList, RendererSettings};
use crate::math::Vec3;

/// Bytes of one encoded light.
pub const LIGHT_LEN: usize = 52;

/// `ParticleLightTypeChoiceList_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum LightKind {
    #[default]
    Point,
    Spot,
    /// A point light without highlights.
    Fx,
    /// A line that shines.
    Capsule,
}

/// How a light fades with the distance d (`380B70`, `380A00`). Past its range there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Falloff {
    /// `(10000 * (1 - l) + 100 * l) / ((1 - l) * d * d + l * d)` with l = `linearity`: 1 at a distance of 100.
    #[default]
    Old,
    /// `1 / (c + l * d + q * d * d)` by [`falloff_curve`](super::falloff_curve) of `half * range` and `zero * range`: 1/2 at the
    /// first. Only when the second is far enough out is it also 1 at 0 and 1/256 there; otherwise the curve is bent and scaled.
    New,
}

/// One light (`2F6A80`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct LightRecord {
    pub position: Vec3,
    pub range: f32,
    /// Linear, with the intensity in it.
    pub color: Vec3,
    /// A spot's direction, a capsule's other end, otherwise 0.
    pub to: Vec3,
    /// The colour at a capsule's other end.
    pub to_color: Vec3,
}

impl LightRecord {
    /// Little-endian, `LIGHT_LEN` bytes: position 0, range 12, colour 16, to 28, its colour 40.
    pub fn write(&self, out: &mut Vec<u8>) {
        put(out, &self.position);
        put(out, &[self.range]);
        [self.color, self.to, self.to_color].iter().for_each(|v| put(out, v));
    }
}

/// A light renderer's fixed settings.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct LightSettings {
    pub kind: LightKind,
    pub falloff: Falloff,
    pub diffuse: bool,
    pub specular: bool,
    pub shadows: bool,
}

/// A light renderer's values for one frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct LightParams {
    /// From 0 to 1.
    pub linearity: f32,
    pub half: f32,
    pub zero: f32,
    /// A spot's half angles in degrees: full light inside the first, none outside the second, between them by the cosine.
    pub cone: [f32; 2],
}

/// What one light renderer adds in a frame.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct LightBatch {
    /// The renderer's position in `m_Renderers`.
    pub renderer: usize,
    pub params: LightParams,
    /// In storage order; `C_OP_RenderStandardLight` makes that the order of birth.
    pub records: Vec<LightRecord>,
}

impl LightBatch {
    /// Appends every record, 52 bytes each.
    pub fn write(&self, out: &mut Vec<u8>) {
        self.records.iter().for_each(|r| r.write(out));
    }
}

impl Batch for LightBatch {
    type Settings = LightSettings;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.lights
    }

    fn reset(&mut self, renderer: usize, _particles: usize) {
        self.renderer = renderer;
        self.params = LightParams::default();
        self.records.clear();
    }
}

impl From<LightSettings> for RendererSettings {
    fn from(s: LightSettings) -> Self {
        RendererSettings::Light(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_as_said() {
        let at = |n: f32| [n, n + 1.0, n + 2.0];
        let r = LightRecord { position: at(1.0), range: 4.0, color: at(5.0), to: at(8.0), to_color: at(11.0) };
        let mut b = Vec::new();
        LightBatch { records: vec![r], ..LightBatch::default() }.write(&mut b);
        assert_eq!(b.len(), LIGHT_LEN);
        let read: Vec<f32> = b.chunks(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        assert_eq!(read, (1..=13).map(|n| n as f32).collect::<Vec<_>>());
    }
}
