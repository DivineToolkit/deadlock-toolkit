//! The Source 2 resource container: the header and block table around every compiled (`*_c`) file.

mod buf;
mod error;
mod fourcc;
mod header;
#[cfg(feature = "kv3")]
pub mod kv3;
pub mod rerl;
mod resource;

#[cfg(test)]
mod testutil;

pub use buf::ResourceBuf;
pub use error::{ResourceError, Result};
pub use fourcc::FourCC;
pub use header::{BlockInfo, Header};
pub use resource::Resource;

/// The only header version the game reads.
pub const HEADER_VERSION: u16 = 12;
