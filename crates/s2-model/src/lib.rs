//! Source 2 compiled models (`vmdl_c`): the block map with the engine's load checks, typed views over the
//! model, mesh and block-map documents, and lossless edits.

#[cfg(feature = "mesh")]
mod buffer;
mod ctrl;
mod diff;
mod edit;
mod error;
#[cfg(test)]
mod fix_tests;
#[cfg(test)]
mod hostile_tests;
mod kv;
mod kvtext;
mod layout;
#[cfg(feature = "mesh")]
pub mod meshopt;
mod model;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod testutil;
pub mod vbib;
mod view;

#[cfg(feature = "mesh")]
pub use buffer::{decode_stored, encode_stored, BufferInfo, Codec};
pub use ctrl::{BufferDesc, Ctrl, EmbeddedAnimation, LayoutField, MeshEntry, MeshForm};
pub use diff::changed_leaves;
pub use edit::AttachmentEdit;
pub use error::{CodecError, Error, RefKind, Result};
pub use layout::{Format, VertexElement, VertexLayout};
pub use model::{BufferAt, BufferList, Limits, Model, Oddity, Role, MAX_BUFFER_BYTES, MAX_MODEL_HEAP};
pub use view::{
    bone_flags, is_camera_attachment, AnimGraphRef, Attachment, BodyGroups, Bone, CameraAttachment, CameraAttachments, CameraUse, DrawCall, Influence, Lods,
    MaterialGroup, Mesh, MeshBone, MeshSkeleton, ModelInfo, SceneObject, FLAG_MODEL_DOC,
};
