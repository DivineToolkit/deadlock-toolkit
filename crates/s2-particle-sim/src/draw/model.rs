use super::{put, Batch, DrawList, RendererSettings};

/// Bytes of one encoded model.
pub const MODEL_LEN: usize = 80;

/// How a model picks the parts it shows (`m_nSubModelFieldType`), by [`ModelRecord::meshes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Meshes {
    /// Those it shows by itself.
    #[default]
    Default,
    /// The body group of the first number has the choice of the second.
    BodyGroup,
    /// Only the mesh group of the second number.
    Group,
    /// The mesh groups whose bit is set in the second number.
    Mask,
}

/// One particle's model (`2EB070`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct ModelRecord {
    /// A position in [`ModelSettings::models`], or -1 for the model of [`ModelSettings::point`].
    pub model: i32,
    /// From the model's space to the world, by rows, without [`ModelSettings::center`].
    pub transform: [[f32; 4]; 3],
    /// sRGB red, green, blue and linear alpha.
    pub color: [u8; 4],
    pub skin: i32,
    /// What plays when the model has neither name of the settings, or -1.
    pub sequence: i32,
    /// `time * rate / frames of the sequence` is how much of it has played: its fraction when it loops, otherwise at most 1.
    pub time: f32,
    pub rate: f32,
    /// For [`Meshes`]; both -1 when nothing sets them, and the model shows what it does by itself.
    pub meshes: [i32; 2],
}

impl ModelRecord {
    /// Little-endian, `MODEL_LEN` bytes: transform 0, colour 48, model 52, skin 56, sequence 60, time 64, rate 68, meshes 72.
    pub fn write(&self, out: &mut Vec<u8>) {
        self.transform.iter().for_each(|row| put(out, row));
        out.extend(self.color);
        [self.model, self.skin, self.sequence].iter().for_each(|v| out.extend(v.to_le_bytes()));
        put(out, &[self.time, self.rate]);
        self.meshes.iter().for_each(|v| out.extend(v.to_le_bytes()));
    }
}

/// A model renderer's fixed settings.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct ModelSettings {
    /// `m_ModelList`; an entry without a model draws nothing.
    pub models: Vec<Option<String>>,
    /// The control point whose model comes before those of the list.
    pub point: Option<usize>,
    /// Whether the middle of the model's box is its origin: move it there before the transform.
    pub center: bool,
    /// Without it the model stands as it was bound, until [`ModelBatch::blended`].
    pub animated: bool,
    /// Drawn among the system's other renderers from the start. The game also does it for a model with sequences and blended
    /// materials unless `apart` is set, and leaves it out for models without sequences (`2E91F0`).
    pub interleaved: bool,
    /// Never drawn among the system's other renderers (`m_bDoNotDrawInParticlePass`).
    pub apart: bool,
    /// The engine looks this name up in the first model of the list and plays the same number in the others.
    pub sequence: String,
    /// `m_ActivityName`; empty when it names none.
    pub activity: String,
    /// Loops whatever the sequence says.
    pub looping: bool,
    /// What [`ModelRecord::meshes`] means.
    pub meshes: Meshes,
    /// Replaces the model's own materials.
    pub material: Option<String>,
    /// Whether `material` also replaces translucent ones and those that refuse it.
    pub replaces_all: bool,
    /// The names that the materials' expressions read [`ModelBatch::variables`] by.
    pub variables: Vec<String>,
    /// Whether the models cast shadows.
    pub shadows: bool,
}

/// What one model renderer draws in a frame.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct ModelBatch {
    /// The renderer's position in `m_Renderers`.
    pub renderer: usize,
    /// Whether the models blend with what is behind them, in their turn among the system's renderers, and all of them are
    /// animated. Otherwise the scene draws them as it draws any other. It begins with the first alpha below 1 and stays.
    pub blended: bool,
    pub records: Vec<ModelRecord>,
    /// For each record one value per name of [`ModelSettings::variables`].
    pub variables: Vec<[f32; 4]>,
}

impl ModelBatch {
    /// Appends every record, 80 bytes each, and then the variables.
    pub fn write(&self, out: &mut Vec<u8>) {
        self.records.iter().for_each(|r| r.write(out));
        self.variables.iter().for_each(|v| put(out, v));
    }
}

impl Batch for ModelBatch {
    type Settings = ModelSettings;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.models
    }

    fn reset(&mut self, renderer: usize, _particles: usize) {
        self.renderer = renderer;
        self.blended = false;
        self.records.clear();
        self.variables.clear();
    }
}

impl From<ModelSettings> for RendererSettings {
    fn from(s: ModelSettings) -> Self {
        RendererSettings::Model(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_as_said() {
        let r = ModelRecord {
            model: -1,
            transform: [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0], [9.0, 10.0, 11.0, 12.0]],
            color: [1, 2, 3, 4],
            skin: 2,
            sequence: 3,
            time: 13.0,
            rate: 14.0,
            meshes: [5, 6],
        };
        let batch = ModelBatch { renderer: 0, records: vec![r], variables: vec![[15.0; 4]], blended: false };
        let mut b = Vec::new();
        batch.write(&mut b);
        assert_eq!(b.len(), MODEL_LEN + 16);
        let word = |at: usize| [b[at], b[at + 1], b[at + 2], b[at + 3]];
        assert_eq!([0, 12, 16, 44, 64, 68, 80].map(|at| f32::from_le_bytes(word(at))), [1.0, 4.0, 5.0, 12.0, 13.0, 14.0, 15.0]);
        assert_eq!([52, 56, 60, 72, 76].map(|at| i32::from_le_bytes(word(at))), [-1, 2, 3, 5, 6]);
        assert_eq!(word(48), [1, 2, 3, 4]);
    }
}
