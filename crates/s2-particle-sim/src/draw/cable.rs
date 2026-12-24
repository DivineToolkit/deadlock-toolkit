use super::{put, Batch, DrawList, RendererSettings, StripRecord};
use crate::math::Vec3;

/// A cable renderer's fixed settings: a round tube through the particles, lit and opaque (`C48D0`).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CableSettings {
    pub material: Option<String>,
    /// The least and most steps of a segment's curve (`C7910`). Between them it has
    /// `min(length / 2 * focal / distance, 1) * step_scale * floor(width * 64 / 1920)`, cut to a power of two, where width is
    /// the picture's in pixels; a bend of more than 0.1 (one minus the cosine) doubles it and one of more than 0.8 doubles it
    /// again, up to 128.
    pub steps: [i32; 2],
    pub step_scale: f32,
    /// Corners round the tube; without it 4, 8, 12 or 16 by its size in the picture.
    pub sides: Option<u32>,
    /// The names the material's expressions read [`CableBatch::floats`] by.
    pub floats: Vec<String>,
    /// And those of [`CableBatch::vectors`].
    pub vectors: Vec<String>,
}

/// How a cable's textures lie.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct CableParams {
    /// Repeats round the tube, and along it for each 1 of the records' `v`.
    pub repeats: [f32; 2],
    /// Added round and along, for the colour texture and for the normal map.
    pub color_offset: [f32; 2],
    pub normal_offset: [f32; 2],
}

/// What one cable renderer draws in a frame.
///
/// A record is drawn from `points[1]` to `points[2]`, place and radius by the uniform Catmull-Rom curve of all four points, as
/// a [strip's](StripRecord) is, but as a tube: `normals` are where the way round begins at both ends. A radius that comes out
/// below 0 is none. Only the points, `colors`, `v` and `normals` are set.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct CableBatch {
    /// The renderer's position in `m_Renderers`.
    pub renderer: usize,
    pub params: CableParams,
    /// Where the light is taken from; without it, where the cable is.
    pub light: Option<Vec3>,
    pub floats: Vec<f32>,
    pub vectors: Vec<Vec3>,
    /// From the first particle to the last; with caps one more at each end.
    pub records: Vec<StripRecord>,
}

impl CableBatch {
    /// Appends every record, 148 bytes each, and then the numbers and vectors for the material.
    pub fn write(&self, out: &mut Vec<u8>) {
        self.records.iter().for_each(|r| r.write(out));
        put(out, &self.floats);
        self.vectors.iter().for_each(|v| put(out, v));
    }
}

impl Batch for CableBatch {
    type Settings = CableSettings;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.cables
    }

    fn reset(&mut self, renderer: usize, _particles: usize) {
        self.renderer = renderer;
        self.params = CableParams::default();
        self.light = None;
        self.floats.clear();
        self.vectors.clear();
        self.records.clear();
    }
}

impl From<CableSettings> for RendererSettings {
    fn from(s: CableSettings) -> Self {
        RendererSettings::Cable(s)
    }
}
