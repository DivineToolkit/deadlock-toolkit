use s2_resource::{FourCC, ResourceError};

/// What a reference in the block map is for, as the engine's messages name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RefKind {
    MeshData,
    Morph,
    Vbib,
    ToolsVbib,
    AnimGroup,
    Animation,
    Sequences,
    Physics,
    DistanceField,
}

impl RefKind {
    /// The FourCC the engine expects at the index.
    pub fn expected(self) -> FourCC {
        match self {
            Self::MeshData => FourCC::MDAT,
            Self::Morph => FourCC::MRPH,
            Self::Vbib => FourCC::MBUF,
            Self::ToolsVbib => FourCC::TBUF,
            Self::AnimGroup => FourCC::AGRP,
            Self::Animation => FourCC::ANIM,
            Self::Sequences => FourCC::ASEQ,
            Self::Physics => FourCC::PHYS,
            Self::DistanceField => FourCC::DSTF,
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error("no DATA block for resource")]
    NoData,
    #[error("block {index} ({kind}) is not readable KV3: {source}")]
    Kv3 { index: usize, kind: FourCC, source: s2_kv3::Error },
    #[error("CTRL {path}: {reason}")]
    Ctrl { path: String, reason: &'static str },
    #[error("bad block index for {kind:?} ({}): {index}, the resource has {count}", mesh_text(*mesh))]
    BadBlockIndex { kind: RefKind, mesh: Option<usize>, index: i64, count: usize },
    #[error("bad block type for {kind:?} ({}) at {index}: expected {}, got {got}", mesh_text(*mesh), kind.expected())]
    BadBlockType { kind: RefKind, mesh: Option<usize>, index: usize, got: FourCC },
    #[error("missing {kind:?} block for mesh {mesh} (index {index} has no bytes)")]
    MissingBlock { kind: RefKind, mesh: usize, index: usize },
    #[error("missing buffers for mesh {0}: no VBIB block and no vertex buffers")]
    MissingBuffers(usize),
    #[error("block {index} at {path}: {want}")]
    Field { index: usize, path: String, want: &'static str },
    #[error("block {index}: {source}")]
    Edit { index: usize, source: s2_kv3::EditError },
    #[error("block {index} does not encode: {source}")]
    Encode { index: usize, source: s2_kv3::Error },
    #[error("the model has no meshes, so it has no attachments")]
    NoMeshes,
    #[error("no attachment {0:?}")]
    NoAttachment(String),
    #[error("a new attachment {0:?} needs a bone")]
    NeedsBone(String),
    #[error("attachment {name:?} has {count} influences, not {influence}")]
    Influence { name: String, influence: usize, count: usize },
    #[error("no bone {0:?} in the model's skeleton")]
    NoBone(String),
    #[error("no material {0:?} in the model")]
    NoMaterial(String),
    #[error("draw call {mesh}/{object}/{draw} does not exist")]
    NoDrawCall { mesh: usize, object: usize, draw: usize },
    #[error("draw call {mesh}/{object}/{draw}: {reason}")]
    DrawCall { mesh: usize, object: usize, draw: usize, reason: &'static str },
    #[error("decoded documents need {need} heap bytes, the model's limit is {limit}")]
    TooLarge { need: u64, limit: u64 },
    #[error("material name {name:?}: {reason}")]
    MaterialName { name: String, reason: &'static str },
    #[error("attachment {0:?} differs between meshes")]
    AttachmentsDisagree(String),
    #[error("key-value text: {0}")]
    KeyValueText(&'static str),
    #[error("block {index} cannot move: {reason}")]
    Layout { index: usize, reason: &'static str },
    #[error("buffer {0:?} does not exist")]
    NoBuffer(crate::model::BufferAt),
    #[error("buffer {at:?}: {source}")]
    Buffer { at: crate::model::BufferAt, source: CodecError },
    #[error("old-form buffer block {index}: {reason}")]
    Vbib { index: usize, reason: &'static str },
    #[error(transparent)]
    Codec(#[from] CodecError),
    #[error("buffer {at:?}: {semantic} {reason}")]
    Vertex { at: crate::model::BufferAt, semantic: &'static str, reason: &'static str },
    #[error("cloth model {field}: {reason}")]
    FeModel { field: String, reason: &'static str },
}

/// Why a buffer does not decode or encode.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CodecError {
    #[error("stream header {0:#04x} is not a version the engine decodes")]
    Version(u8),
    #[error("element size {0} is not one the codec takes")]
    Stride(usize),
    #[error("{0}")]
    Stream(&'static str),
    #[error("{0} decoded bytes are over the limit")]
    TooLarge(u64),
    #[error("ZSTD frame does not decode")]
    Zstd,
    #[error("decodes to {got} bytes, not count * size = {want}")]
    Size { got: u64, want: u64 },
    #[error("{got} bytes are not a whole number of {stride}-byte elements")]
    Length { got: usize, stride: usize },
}

fn mesh_text(mesh: Option<usize>) -> String {
    mesh.map_or_else(|| "model".to_owned(), |m| format!("mesh {m}"))
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
