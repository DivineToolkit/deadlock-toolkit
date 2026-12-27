use super::{Batch, DrawList, RendererSettings};

/// Of a renderer that draws nothing and only changes the particles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Nothing;

impl Batch for Nothing {
    type Settings = Nothing;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.nothing
    }

    fn reset(&mut self, _renderer: usize, _particles: usize) {}
}

impl From<Nothing> for RendererSettings {
    fn from(_: Nothing) -> Self {
        RendererSettings::Nothing
    }
}
