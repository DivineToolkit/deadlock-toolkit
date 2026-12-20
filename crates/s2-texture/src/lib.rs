//! Source 2 compiled textures (`vtex_c`): header, extra data and mips read losslessly, pixels decoded to RGBA
//! (feature `decode`) and replaced (feature `encode`).

mod error;
mod format;
mod header;
#[cfg(test)]
mod hostile_tests;
mod layout;
mod sheet;
#[cfg(test)]
mod testutil;
mod texture;
mod ycocg;

pub use error::{Error, Result};
pub use format::{Flags, Format};
pub use header::{Extra, ExtraKind, Header, HEADER_LEN};
pub use layout::{Compression, Layout, Level, MipTable, MAX_MIPS};
pub use sheet::{Sequence, Sheet, SheetFrame, SheetImage};
pub use texture::{Limits, Texture, MAX_BYTES};
