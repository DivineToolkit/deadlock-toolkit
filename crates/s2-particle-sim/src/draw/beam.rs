use super::{Batch, DrawList, RendererSettings};
use crate::math::{Quat, Vec3, IDENTITY};

/// A light along a line, laid through a run of particles (`2FCEF0`, `3826E0`, `382440`).
///
/// It is a capsule: a line of twice `half_length` about `center`, along +Y turned by `rotation`, as thick as `radius`. The
/// scene's brightness factor for it is `1 / (radius * half_length)`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct BeamRecord {
    pub center: Vec3,
    pub rotation: Quat,
    pub half_length: f32,
    pub radius: f32,
    pub range: f32,
    /// The distance from which the light goes down smoothly, to nothing at `range`.
    pub fade: f32,
    /// Linear, with the brightness in it, which grows with the length.
    pub color: Vec3,
    /// Half angles in degrees about +X, as in [`OmniRecord::cone`](super::OmniRecord::cone); 180 is all around.
    pub cone: [f32; 2],
}

impl Default for BeamRecord {
    fn default() -> Self {
        BeamRecord { center: [0.0; 3], rotation: IDENTITY, half_length: 0.0, radius: 0.0, range: 0.0, fade: 0.0, color: [0.0; 3], cone: [0.0; 2] }
    }
}

/// A light beam renderer's fixed settings.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct BeamSettings {
    pub shadows: bool,
}

/// What one light beam renderer adds in a frame.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct BeamBatch {
    /// The renderer's position in `m_Renderers`.
    pub renderer: usize,
    pub records: Vec<BeamRecord>,
}

impl Batch for BeamBatch {
    type Settings = BeamSettings;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.beams
    }

    fn reset(&mut self, renderer: usize, _particles: usize) {
        self.renderer = renderer;
        self.records.clear();
    }
}

impl From<BeamSettings> for RendererSettings {
    fn from(s: BeamSettings) -> Self {
        RendererSettings::Beam(s)
    }
}
