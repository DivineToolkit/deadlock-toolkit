use super::{put, Batch, DrawList, RendererSettings};
use crate::math::Vec3;

/// Bytes of one encoded omni light.
pub const OMNI_LEN: usize = 56;

/// One light that fades with the square of the distance (`2F9650`, `3826E0`): at the distance d the scene gets
/// `color / max(1, d * d)`, times `smoothstep((range - d) / (range - fade))` and the cone's
/// `clamp((cos a - cos outer) / (cos inner - cos outer))`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct OmniRecord {
    pub position: Vec3,
    pub range: f32,
    /// Linear, with the brightness in it: what the scene gets, before the square of the distance.
    pub color: Vec3,
    /// The middle of the cone.
    pub direction: Vec3,
    /// The distance from which the light goes down smoothly, to nothing at `range`.
    pub fade: f32,
    /// The size of a light that shines as a sphere.
    pub radius: f32,
    /// Half angles in degrees: full light inside the first, none outside the second, between them by the cosine. 180 is all around.
    pub cone: [f32; 2],
}

impl OmniRecord {
    /// Little-endian, `OMNI_LEN` bytes: position 0, range 12, colour 16, direction 28, fade 40, radius 44, cone 48.
    pub fn write(&self, out: &mut Vec<u8>) {
        put(out, &self.position);
        put(out, &[self.range]);
        put(out, &self.color);
        put(out, &self.direction);
        put(out, &[self.fade, self.radius]);
        put(out, &self.cone);
    }
}

/// An omni light renderer's fixed settings.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct OmniSettings {
    /// A sphere of the record's radius, otherwise a point.
    pub sphere: bool,
    pub shadows: bool,
    /// The game's light style by which it flickers (`m_strLightStyle`); it is in the records once
    /// [`Sim::set_light_style`](crate::Sim::set_light_style) gave it.
    pub style: Option<String>,
}

/// What one omni light renderer adds in a frame.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct OmniBatch {
    /// The renderer's position in `m_Renderers`.
    pub renderer: usize,
    pub records: Vec<OmniRecord>,
}

impl OmniBatch {
    /// Appends every record, 56 bytes each.
    pub fn write(&self, out: &mut Vec<u8>) {
        self.records.iter().for_each(|r| r.write(out));
    }
}

impl Batch for OmniBatch {
    type Settings = OmniSettings;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.omni
    }

    fn reset(&mut self, renderer: usize, _particles: usize) {
        self.renderer = renderer;
        self.records.clear();
    }
}

impl From<OmniSettings> for RendererSettings {
    fn from(s: OmniSettings) -> Self {
        RendererSettings::Omni(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_as_said() {
        let at = |n: f32| [n, n + 1.0, n + 2.0];
        let r = OmniRecord { position: at(1.0), range: 4.0, color: at(5.0), direction: at(8.0), fade: 11.0, radius: 12.0, cone: [13.0, 14.0] };
        let mut b = Vec::new();
        OmniBatch { records: vec![r], ..OmniBatch::default() }.write(&mut b);
        assert_eq!(b.len(), OMNI_LEN);
        let read: Vec<f32> = b.chunks(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        assert_eq!(read, (1..=14).map(|n| n as f32).collect::<Vec<_>>());
    }
}
