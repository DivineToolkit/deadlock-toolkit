//! Source 2 compiled models (`vmdl_c`): the block map with the engine's load checks, typed views over the
//! model, mesh and block-map documents, and lossless edits.

mod ctrl;
mod diff;
mod edit;
mod error;
#[cfg(test)]
mod hostile_tests;
mod kv;
mod model;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod testutil;
mod view;

pub use ctrl::{BufferDesc, Ctrl, EmbeddedAnimation, LayoutField, MeshEntry, MeshForm};
pub use diff::changed_leaves;
pub use edit::AttachmentEdit;
pub use error::{Error, RefKind, Result};
pub use model::{BufferList, Limits, Model, Oddity, Role};
pub use view::{
    bone_flags, is_camera_attachment, AnimGraphRef, Attachment, BodyGroups, Bone, DrawCall, Influence, Lods, MaterialGroup, Mesh, MeshBone, MeshSkeleton,
    ModelInfo, SceneObject, FLAG_MODEL_DOC,
};
