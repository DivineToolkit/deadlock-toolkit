//! Binary KeyValues3 (versions 4 and 5): lossless decode, byte-exact encode, edits by path.

mod error;
mod header;
mod lz4;
mod types;
mod write;
mod zstd;

pub use error::{Error, Result};
pub use lz4::liblz4_version;
pub use types::{Compression, Document, Flag, Guid, Header, Node, Strings, Typed, Val, Version, WireType};
pub use write::EncodeOptions;
pub use zstd::libzstd_version;
