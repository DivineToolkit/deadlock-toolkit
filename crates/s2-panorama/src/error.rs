use crate::Kind;

/// Why a file or an edit is refused; a refused edit changes nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Resource(#[from] s2_resource::ResourceError),
    /// The table runs past DATA: the engine's buffer overflows and the load fails.
    #[error("the image table needs more than the {len} bytes of DATA (entry {entry} of {count})")]
    Truncated { len: usize, entry: usize, count: usize },
    /// The engine would read it as bytes; the crate refuses it.
    #[error("image path {index} is not UTF-8")]
    PathNotUtf8 { index: usize },
    /// The engine reads a path into 260 bytes with its NUL and cuts a longer one; the crate refuses it.
    #[error("image path of {len} bytes, the engine reads at most {max}")]
    PathTooLong { len: usize, max: usize },
    #[error("an image path cannot hold a NUL byte")]
    PathNul,
    #[error("{count} images, a table holds at most 65535")]
    TooManyImages { count: usize },
    #[error("a {got:?} file, not a {want:?}")]
    WrongKind { want: Kind, got: Kind },
    #[error("{0:?} files have no image table")]
    NoTable(Kind),
    #[error("{0:?} files have no lead value of their own")]
    NoLead(Kind),
    #[error("no image {0:?} in the table")]
    NoImage(String),
    #[error("image {0:?} is in the table already")]
    ImageExists(String),
    /// DATA is written from [`crate::File::data`], never as raw bytes.
    #[error("DATA is written from the split data; edit it through data_mut")]
    DataBlock,
    #[error("the {0} block is null and cannot be moved")]
    NullBlock(s2_resource::FourCC),
    /// Only styles (and layouts, with feature `layout`) name images in their content.
    #[error("{0:?} files name no images in their content")]
    NoReferences(Kind),
    #[error("the body is not UTF-8 text: {0}")]
    NotText(#[from] std::str::Utf8Error),
    #[error(transparent)]
    Style(#[from] crate::style::StyleError),
    #[cfg(feature = "layout")]
    #[error(transparent)]
    Layout(#[from] crate::layout::LayoutError),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
