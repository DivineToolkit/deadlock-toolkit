use super::{Batch, DrawList, RendererSettings};
use crate::math::Vec3;

/// One shake of the screen that starts.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct ShakeRecord {
    /// The number of the particle that shakes, which it does once unless something else writes its scratch
    /// attribute, where the engine marks it. No other of the system has it.
    pub particle: u64,
    pub position: Vec3,
    pub amplitude: f32,
    pub frequency: f32,
    /// Seconds.
    pub duration: f32,
    pub radius: f32,
}

/// A screen shake renderer's fixed settings.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct ShakeSettings {
    /// The control point whose object alone feels it. The game does not use the radius then.
    pub only_at: Option<usize>,
}

/// The shakes that one renderer started in the last frame.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct ShakeBatch {
    /// The renderer's position in `m_Renderers`.
    pub renderer: usize,
    pub records: Vec<ShakeRecord>,
}

impl Batch for ShakeBatch {
    type Settings = ShakeSettings;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.shakes
    }

    fn reset(&mut self, renderer: usize, _particles: usize) {
        self.renderer = renderer;
        self.records.clear();
    }
}

impl From<ShakeSettings> for RendererSettings {
    fn from(s: ShakeSettings) -> Self {
        RendererSettings::Shake(s)
    }
}
