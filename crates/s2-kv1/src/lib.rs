//! Valve's text KeyValues (KV1): lossless parse, byte-identical write, edits that touch only what they change.

mod error;

pub use error::{EditError, Error, Result};
