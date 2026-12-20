//! Source 2 compiled sounds (`vsnd_c`) and sound events (`vsndevts_c`), read and written as the game ships them.

mod check;
mod error;
mod info;
pub mod mp3;
mod replace;
mod sound;
#[cfg(test)]
mod testutil;

pub use check::{pcm_samples, Issue, StreamCheck};
pub use error::{Error, Result};
pub use info::{duration_of, CurvePoint, Envelope, Format, SoundInfo};
pub use replace::{stream_fields, Loop, Replace, Stream, StreamFields};
pub use sound::{Limits, Sound, DEFAULT_CONTAINER, MAX_STREAM, SOUND_VERSION};
