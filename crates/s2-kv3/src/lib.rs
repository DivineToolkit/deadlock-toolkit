//! Binary KeyValues3 (versions 4 and 5): lossless decode, byte-exact encode, edits by path.

mod error;
mod types;

pub use error::{Error, Result};
pub use types::{Compression, Document, Flag, Guid, Header, Node, Strings, Typed, Val, Version, WireType};
