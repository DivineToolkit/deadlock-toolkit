//! Source 2 compiled models (`vmdl_c`): the block map with the engine's load checks, typed views over the
//! model, mesh and block-map documents, and lossless edits.

#[cfg(feature = "mesh")]
mod assemble;
#[cfg(feature = "mesh")]
mod attr;
#[cfg(feature = "mesh")]
mod budget;
#[cfg(feature = "mesh")]
mod buffer;
mod ctrl;
mod diff;
#[cfg(feature = "mesh")]
mod draw;
mod edit;
#[cfg(test)]
mod edit_tests;
mod error;
mod fe;
mod hitbox;
#[cfg(test)]
mod hostile_tests;
mod kv;
mod kvtext;
mod layout;
mod model;
mod pose;
#[cfg(test)]
mod review_tests;
#[cfg(feature = "mesh")]
mod skin;
#[cfg(feature = "mesh")]
pub mod stream;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod testutil;
pub mod vbib;
mod view;

#[cfg(feature = "mesh")]
pub use assemble::Part;
#[cfg(feature = "mesh")]
pub use attr::{unpack_tangent_frame, Attribute, Values, VertexData};
#[cfg(feature = "mesh")]
pub use buffer::{decode_stored, encode_stored, BufferInfo, Codec};
pub use ctrl::{BufferDesc, Ctrl, EmbeddedAnimation, LayoutField, MeshEntry, MeshForm};
pub use diff::changed_leaves;
#[cfg(feature = "mesh")]
pub use draw::Draw;
pub use edit::AttachmentEdit;
pub use error::{CodecError, Error, RefKind, Result};
pub use fe::{
    FeAnimStrayRadius, FeCtrlOffset, FeModel, FeNodeBase, FeNodeIntegrator, FeNodeReverseOffset, FeNodeWindBase, FeRod, FeSphereRigid, FeTaperedCapsuleRigid,
    FeTransform,
};
pub use hitbox::{Hitbox, HitboxSet, HitboxShape};
pub use layout::{Format, VertexElement, VertexLayout};
pub use model::{BufferAt, BufferList, Limits, Model, Oddity, Role, MAX_BUFFER_BYTES, MAX_MODEL_HEAP};
pub use pose::BonePose;
#[cfg(feature = "mesh")]
pub use skin::Vertices;
pub use view::{
    bone_flags, is_camera_attachment, AnimGraphRef, Attachment, BodyGroups, Bone, CameraAttachment, CameraAttachments, CameraUse, DrawCall, Influence, Lods,
    MaterialGroup, Mesh, MeshBone, MeshSkeleton, ModelInfo, SceneObject, FLAG_MODEL_DOC,
};
