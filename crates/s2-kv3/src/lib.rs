//! Binary KeyValues3 (versions 4 and 5): lossless decode, byte-exact encode, edits by path.

mod budget;
mod edit;
mod error;
mod header;
#[cfg(test)]
mod hostile_tests;
mod like;
mod lz4;
mod mend;
pub mod patch;
mod path;
mod port;
mod read;
mod same;
mod shape;
mod types;
mod value;
mod walk;
mod write;
mod zstd;

pub use budget::MAX as DEFAULT_MAX_HEAP;
pub use edit::{NodeRef, Number};
pub use error::{EditError, Error, Result};
pub use lz4::liblz4_version;
pub use mend::mended;
pub use path::{Path, PathError, Seg};
pub use read::{decode, decode_with, payload, payload_with, DecodeOptions, Payload, MAX_DEPTH};
pub use same::{first_difference, same_values};
pub use types::{Compression, Document, Flag, Guid, Header, Node, Strings, Typed, Val, Version, WireType};
pub use value::Value;
pub use walk::Leaves;
pub use write::EncodeOptions;
pub use zstd::libzstd_version;
