//! Source 2 compiled Panorama UI files, read and written as `panorama.dll` reads them: styles (`vcss_c`),
//! layouts (`vxml_c`), vector images (`vsvg_c`), scripts (`vts_c`), dynamic images (`vpdi_c`) and the manifest
//! (`vrman_c`, kept whole).
//!
//! DATA of every kind but scripts and manifests is a lead u32, a u16 image count, the entries
//! (`path\0`, u16 width, u16 height, and a u32 source CRC from resource version 3), then the body. [`File`]
//! splits it into a [`Data`] and writes it back byte for byte, other blocks as they were.
//!
//! The lead u32: a vector image's is the CRC-32 of its body and is recomputed on write; a layout's is the CRC-32 of
//! its source `.xml`; a style's comes from a compiler formula that is not known and is kept as read. The engine
//! compares it only to skip a hot reload of an unchanged file.

mod data;
mod error;
mod file;
mod kind;

pub use data::{Data, ImageRef, MAX_PATH, SOURCE_CRC_VERSION};
pub use error::{Error, Result};
pub use file::File;
pub use kind::Kind;
