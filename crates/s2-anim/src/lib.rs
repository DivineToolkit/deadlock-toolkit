//! Source 2 compiled animation skeletons (`vnmskel_c`) and clips (`vnmclip_c`), read as the game ships them.
//! Clip poses decode and interpolate with the arithmetic of `animationsystem.dll`.

mod doc;
mod error;
mod skeleton;
#[cfg(test)]
mod testutil;
mod transform;

pub use doc::Limits;
pub use error::{Error, Result};
pub use skeleton::{Bone, BoneMask, Skeleton, WeightList};
pub use transform::Transform;
