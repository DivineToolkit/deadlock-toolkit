use super::{put, Batch, DrawList, RendererSettings};

/// Bytes of one encoded projection.
pub const PROJECTED_LEN: usize = 64;

/// A material that one particle lays on the surfaces inside its box (`2F2B50`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct ProjectedRecord {
    /// From a cube of side 1 about the origin to the world, by rows. The box is always centred on the particle. The
    /// material looks along the cube's z; the texture's u grows with x and its v against y.
    pub transform: [[f32; 4]; 3],
    /// sRGB red, green, blue and linear alpha.
    pub color: [u8; 4],
    /// A position in [`ProjectedSettings::materials`].
    pub material: i32,
    pub sequence: f32,
    /// That of the second texture, not rounded.
    pub sequence1: f32,
}

impl ProjectedRecord {
    /// Little-endian, `PROJECTED_LEN` bytes: transform 0, colour 48, material 52, sequence 56, sequence1 60.
    pub fn write(&self, out: &mut Vec<u8>) {
        self.transform.iter().for_each(|row| put(out, row));
        out.extend(self.color);
        out.extend(self.material.to_le_bytes());
        put(out, &[self.sequence, self.sequence1]);
    }
}

/// The fixed settings of a renderer that projects.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct ProjectedSettings {
    pub materials: Vec<Option<String>>,
    /// Mirrors the texture's u.
    pub flip: bool,
    pub animation_rate: f32,
    /// The names that the materials' expressions read [`ProjectedBatch::variables`] by.
    pub variables: Vec<String>,
}

/// What one such renderer draws in a frame. It changes surfaces before the scene lights them.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct ProjectedBatch {
    /// The renderer's position in `m_Renderers`.
    pub renderer: usize,
    /// In storage order, which is that of birth only with [`ProjectedSettings::variables`].
    pub records: Vec<ProjectedRecord>,
    /// For each record one value per name of [`ProjectedSettings::variables`].
    pub variables: Vec<[f32; 4]>,
}

impl ProjectedBatch {
    /// Appends every record, 64 bytes each, and then the variables.
    pub fn write(&self, out: &mut Vec<u8>) {
        self.records.iter().for_each(|r| r.write(out));
        self.variables.iter().for_each(|v| put(out, v));
    }
}

impl Batch for ProjectedBatch {
    type Settings = ProjectedSettings;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.projected
    }

    fn reset(&mut self, renderer: usize, _particles: usize) {
        self.renderer = renderer;
        self.records.clear();
        self.variables.clear();
    }
}

impl From<ProjectedSettings> for RendererSettings {
    fn from(s: ProjectedSettings) -> Self {
        RendererSettings::Projected(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_as_said() {
        let transform = [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0], [9.0, 10.0, 11.0, 12.0]];
        let r = ProjectedRecord { transform, color: [1, 2, 3, 4], material: 2, sequence: 13.0, sequence1: 13.5 };
        let mut b = Vec::new();
        ProjectedBatch { renderer: 0, records: vec![r], variables: vec![[14.0; 4]] }.write(&mut b);
        assert_eq!(b.len(), PROJECTED_LEN + 16);
        let word = |at: usize| [b[at], b[at + 1], b[at + 2], b[at + 3]];
        assert_eq!([0, 16, 44, 56, 60, 64].map(|at| f32::from_le_bytes(word(at))), [1.0, 5.0, 12.0, 13.0, 13.5, 14.0]);
        assert_eq!([word(48), word(52)], [[1, 2, 3, 4], [2, 0, 0, 0]]);
    }
}
