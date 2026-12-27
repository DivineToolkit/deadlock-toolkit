use super::{Batch, DrawList, RendererSettings};

/// The textures a status effect puts over the materials of a model (`304DA0`), under the names those give them.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct StatusSettings {
    /// `$SFXColorWarp`.
    pub color_warp: Option<String>,
    /// `$SFXNormal`.
    pub normal: Option<String>,
    /// `$SFXMetalness`.
    pub metalness: Option<String>,
    /// `$SFXRoughness`.
    pub roughness: Option<String>,
    /// `$SFXSelfIllum`.
    pub self_illum: Option<String>,
    /// `$SFXDetail`. With one, the material's `D_DETAIL` is 1.
    pub detail: Option<String>,
}

/// What a status effect sets in the materials of the model it is on. The renderer itself draws nothing.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct StatusBatch {
    /// The renderer's position in `m_Renderers`.
    pub renderer: usize,
    /// Material parameters by name, such as `$SFXSelfIllumAmount`, from the system's first particle. One that is not here
    /// keeps the material's own value.
    pub values: Vec<(&'static str, f32)>,
}

impl Batch for StatusBatch {
    type Settings = StatusSettings;

    fn of(list: &mut DrawList) -> &mut Vec<Self> {
        &mut list.statuses
    }

    fn reset(&mut self, renderer: usize, _particles: usize) {
        self.renderer = renderer;
        self.values.clear();
    }
}

impl From<StatusSettings> for RendererSettings {
    fn from(s: StatusSettings) -> Self {
        RendererSettings::Status(s)
    }
}
