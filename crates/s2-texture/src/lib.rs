//! Source 2 compiled textures (`vtex_c`): header, extra data and mips read losslessly, pixels decoded to RGBA
//! (feature `decode`) and replaced (feature `encode`).

#[cfg(feature = "decode")]
mod decode;
#[cfg(feature = "encode")]
mod encode;
mod error;
#[cfg(feature = "encode")]
mod filter;
mod format;
mod header;
#[cfg(test)]
mod hostile_tests;
mod image;
mod layout;
mod mips;
mod sheet;
#[cfg(test)]
mod testutil;
mod texture;
mod ycocg;

#[cfg(feature = "encode")]
pub use encode::{ati1n_texture, ati1n_texture_with, png_texture, png_texture_from};
pub use error::{Error, Result};
pub use format::{Flags, Format};
pub use header::{Extra, ExtraKind, Header, HEADER_LEN};
pub use image::{Image, Pixels};
pub use layout::{Compression, Layout, Level, MipTable, MAX_MIPS};
pub use mips::{AlphaMips, ColorMips, MipFilters};
pub use sheet::{FrameBlend, Sequence, Sheet, SheetFrame, SheetImage, SheetSlots, SHEET_SLOTS};
pub use texture::{Limits, Texture, MAX_BYTES};
