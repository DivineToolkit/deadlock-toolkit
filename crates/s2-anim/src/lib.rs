//! Source 2 compiled animation skeletons (`vnmskel_c`) and clips (`vnmclip_c`), read and written as the game ships them,
//! and the older animations embedded in models.
//! Clip poses decode and interpolate with the arithmetic of `animationsystem.dll`.

mod clip;
mod decode;
mod doc;
mod edit;
mod embedded;
mod encode;
mod error;
#[cfg(test)]
mod memory_tests;
mod skeleton;
#[cfg(test)]
mod testutil;
mod transform;
mod write;

pub use clip::{Clip, Event, EventKind, ParticleEvent, Range, RootMotion, SyncEvent, SyncTrack, Track};
pub use decode::{blend, decode_rotation, decode_value, FrameTime};
pub use doc::Limits;
pub use edit::duration_for;
pub use embedded::{
    decode_quaternion48, half_to_f32, BoneSample, Channel, ChannelKind, EmbeddedAnimation, EmbeddedAnimations, FrameBlock, KeyBone, Movement, Segment,
};
pub use encode::{
    additive_delta, check_frames, check_tracks, compress, dropped_component, encode_frames, encode_rotation, encode_rotation_dropping, encode_value,
    largest_component, rotation_difference, FLAT_LENGTH, UNIT_TOLERANCE,
};
pub use error::{Error, Result};
pub use skeleton::{Bone, BoneMask, Skeleton, WeightList, MAX_BONES};
pub use transform::Transform;
