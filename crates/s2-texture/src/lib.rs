//! Source 2 compiled textures (`vtex_c`): header, extra data and mips read losslessly, pixels decoded to RGBA
//! (feature `decode`) and replaced (feature `encode`).

mod error;
mod format;
mod header;
#[cfg(test)]
mod testutil;

pub use error::{Error, Result};
pub use format::{Flags, Format};
pub use header::{Extra, ExtraKind, Header, HEADER_LEN};
