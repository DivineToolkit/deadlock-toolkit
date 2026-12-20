//! Source 2 compiled Panorama UI files, read and written as `panorama.dll` reads them: styles (`vcss_c`),
//! layouts (`vxml_c`), vector images (`vsvg_c`), scripts (`vts_c`), dynamic images (`vpdi_c`) and the manifest
//! (`vrman_c`, kept whole).
//!
//! DATA of every kind but scripts and manifests is a lead u32, a u16 image count, the entries
//! (`path\0`, u16 width, u16 height, and a u32 source CRC from resource version 3), then the body. [`File`]
//! splits it into a [`Data`] and writes it back byte for byte, other blocks as they were.
//!
//! The lead u32: a vector image's is the CRC-32 of its body; a style's is the CRC-32 of its body XOR the CRC-32 of
//! its source `.css`; both follow a body edit. A layout's is the CRC-32 of its source `.xml`. The engine compares
//! it only to skip a hot reload of an unchanged file.
//!
//! The image table ([`table`]) gives the size a texture is drawn at only when the texture carries no size of its
//! own: a kind-3 fill size, or the header size of an inline DXT5 image (formats 17, 18, 30); such a texture ignores
//! every table. To ship a larger image, give the texture its new fill size and leave the styles and layouts alone.
//! Dynamic images (`vpdi`) tables are read but never put in the size dictionary. Edits that change which images a
//! file names keep the table and `RERL` in step through [`File::sync_images`] and the file-level edits built on it.
//! [`link`] turns the names files use into the resource paths the engine opens; the `layout` module (feature
//! `layout`) reads and edits a layout's tree, which is what the engine builds the layout from. [`style`] scans a
//! style's text as the engine's loader does, edits its values and URLs, checks values, and runs the engine's define
//! replacement over the styles a layout loads; the `index` module (feature `layout`) indexes images, tokens and
//! includes over a set of files.

mod data;
mod error;
mod file;
#[cfg(feature = "layout")]
pub mod index;
mod kind;
#[cfg(feature = "layout")]
pub mod layout;
pub mod link;
pub mod style;
mod sync;
pub mod table;
mod text;

pub use data::{Data, ImageRef, MAX_PATH, SOURCE_CRC_VERSION};
pub use error::{Error, Result};
pub use file::File;
pub use kind::Kind;
pub use sync::Synced;
pub use table::{rebuild, ImageInfo, Rebuilt};
