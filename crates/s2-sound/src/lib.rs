//! Source 2 compiled sounds (`vsnd_c`) and sound events (`vsndevts_c`), read and written as the game ships them.
//! Feature `decode` adds an MP3 decoder for samples and the envelope of a new MP3 stream.

mod check;
mod decode;
mod envelope;
mod error;
mod events;
mod info;
pub mod mp3;
mod replace;
mod sound;
#[cfg(test)]
mod testutil;

pub use check::{pcm_samples, Issue, StreamCheck};
pub use decode::{decode, Pcm, MAX_DECODED};
pub use envelope::{curve, envelope_points, pcm_to_f32, window_samples, EnvelopeMode};
pub use error::{Error, Result};
pub use events::{event_hash, murmur2, text_duration, Collision, Event, EventIndex, SoundEvents, AUTO_DURATION_FLAG, EVENTS_VERSION, EVENT_HASH_SEED};
pub use info::{duration_of, CurvePoint, Envelope, Format, SoundInfo};
pub use replace::{stream_fields, EnvelopeFrom, Loop, Replace, Stream, StreamFields};
pub use sound::{Limits, Sound, DEFAULT_CONTAINER, MAX_STREAM, SOUND_VERSION};
