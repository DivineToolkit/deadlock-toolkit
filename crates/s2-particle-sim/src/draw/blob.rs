use super::{Batch, DrawList, RendererSettings};
use crate::math::Vec3;

/// A blob renderer's fixed settings.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct BlobSettings {
    /// `None` draws nothing.
    pub material: Option<String>,
    /// The parameters of the material that [`BlobBatch::variables`] sets, in its order.
    pub variables: Vec<String>,
}

/// A liquid: one surface round all the particles of the system (`2E4720`, `115F0`, `12770` and the shader).
///
/// With R = `cutoff`, r = `radius` and k = 1 / (2 * R * R), a particle at the distance d adds `(d * d * k - 0.5)^2` to the field
/// where d is not above R. The surface is where the field is `(r * r * k - 0.5)^2`, so a particle alone is a ball of the
/// radius r and near ones melt together. Its normal at p is `unit(sum(f(p, q) * (p - q)))` over the particles q, f being
/// what each adds.
///
/// The sizes and places are the engine's. The field, the normal and the triangles were read from the shader and never
/// compared with a picture: of its 16 programs the engine picks four, which all make this surface. That there is none without
/// particles is inferred.
///
/// It is made of triangles by marching cubes. The cubes are `max(cube, 0.15)` wide and start at the smallest coordinate of
/// the particles minus `R + 0.01 * cube`, on each axis; they reach as far beyond the largest. On an edge between two corners
/// the vertex is at `a / (a - b)`, where a and b are what the field lacks there.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct BlobBatch {
    /// The renderer's position in `m_Renderers`.
    pub renderer: usize,
    /// 0 counts as 0.15.
    pub cube: f32,
    pub cutoff: f32,
    /// Always below `cutoff`.
    pub radius: f32,
    /// Where the particles are; empty when there is nothing to draw, as with a `cutoff` or `radius` below 0.01. Their own size and colour do not count.
    pub points: Vec<Vec3>,
    pub variables: Vec<[f32; 4]>,
}

impl Batch for BlobBatch {
    type Settings = BlobSettings;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.blobs
    }

    fn reset(&mut self, renderer: usize, _particles: usize) {
        self.renderer = renderer;
        (self.cube, self.cutoff, self.radius) = (0.0, 0.0, 0.0);
        self.points.clear();
        self.variables.clear();
    }
}

impl From<BlobSettings> for RendererSettings {
    fn from(s: BlobSettings) -> Self {
        RendererSettings::Blob(s)
    }
}
