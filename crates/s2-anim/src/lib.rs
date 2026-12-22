//! Source 2 compiled animation skeletons (`vnmskel_c`) and clips (`vnmclip_c`), read as the game ships them.
//! Clip poses decode and interpolate with the arithmetic of `animationsystem.dll`.

mod clip;
mod decode;
mod doc;
mod error;
mod skeleton;
#[cfg(test)]
mod testutil;
mod transform;
mod write;

pub use clip::{Clip, Event, EventKind, ParticleEvent, Range, RootMotion, SyncEvent, SyncTrack, Track};
pub use decode::{blend, decode_rotation, decode_value, FrameTime};
pub use doc::Limits;
pub use error::{Error, Result};
pub use skeleton::{Bone, BoneMask, Skeleton, WeightList, MAX_BONES};
pub use transform::Transform;
