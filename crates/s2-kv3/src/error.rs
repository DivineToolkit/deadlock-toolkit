use crate::edit::Number;
use crate::path::Path;
use crate::types::{Flag, WireType};

/// Decode and encode failures.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("block is {len} bytes, at least {need} are needed")]
    Truncated { len: usize, need: usize },
    #[error("not a binary KV3 block (magic {0:#010x})")]
    BadMagic(u32),
    #[error("KV3 magic {0:#010x} is an older version; only 4 and 5 are supported")]
    UnsupportedVersion(u32),
    #[error("{what} is {value}, more than the {limit} this block can hold")]
    TooLarge { what: &'static str, value: u64, limit: u64 },
    #[error("{what} needs more bytes than its buffer has")]
    OutOfRange { what: &'static str },
    #[error("{what} ends at {got}, the header says {want}")]
    Layout { what: &'static str, got: u64, want: u64 },
    #[error("missing 0xFFEEDD00 trailer {at}")]
    MissingTrailer { at: &'static str },
    #[error("{what} failed to decompress")]
    Decompress { what: &'static str },
    #[error("{what} decompressed to {got} bytes, the header says {want}")]
    DecompressedSize { what: &'static str, got: u64, want: u64 },
    #[error("blob sizes sum to {sum}, the header says {total}")]
    BlobTotal { sum: u64, total: u64 },
    #[error("blob chunk of {got} bytes, at most {max} allowed here")]
    BlobChunk { got: u64, max: u64 },
    #[error("more blob nodes than the {0} blobs in the block")]
    BlobCount(usize),
    #[error("unknown node type {0}")]
    UnknownType(u8),
    #[error("node type {ty:?} needs KV3 version {need}")]
    TypeNeedsVersion { ty: WireType, need: u32 },
    #[error("flag byte {0} is not between 1 and 7")]
    BadFlag(u8),
    #[error("flag {flag:?} is not allowed on type {ty:?}")]
    FlagOnType { flag: Flag, ty: WireType },
    #[error("a typed array cannot be empty")]
    EmptyTypedArray,
    #[error("string {0} of the table is not UTF-8")]
    NotUtf8(usize),
    #[error("nesting is deeper than {0}")]
    TooDeep(usize),
    #[error("a {ty:?} node cannot hold {value}")]
    ValueMismatch { ty: WireType, value: &'static str },
    #[error("{what} is {value}, it does not fit its wire field")]
    FieldOverflow { what: &'static str, value: u64 },
    #[error("type {ty:?} cannot be written in KV3 version {version}")]
    NotInVersion { ty: WireType, version: u32 },
    #[error("{what} failed to compress")]
    Compress { what: &'static str },
    #[error("{what}: could not allocate {bytes} bytes")]
    Alloc { what: &'static str, bytes: u64 },
    #[error("{what} contains a NUL byte, which the string table cannot store")]
    NulInString { what: &'static str },
    #[error(transparent)]
    Edit(#[from] EditError),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Failures of edits on a [`crate::Document`].
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum EditError {
    #[error("{path}: no such node")]
    NotFound { path: Path },
    #[error("{path}: a {ty:?} node is not a number")]
    NotANumber { path: Path, ty: WireType },
    #[error("{path}: a {ty:?} node is not a string")]
    NotAString { path: Path, ty: WireType },
    #[error("{path}: a {ty:?} node is not an array")]
    NotAnArray { path: Path, ty: WireType },
    #[error("{path}: {value:?} does not fit a {ty:?} node without loss")]
    Lossy { path: Path, value: Number, ty: WireType },
    #[error("{path}: a {got:?} item cannot join an array of {elem:?}")]
    ElementType { path: Path, elem: WireType, got: WireType },
    #[error("{path}: index {index} is past the {len} items")]
    Index { path: Path, index: usize, len: usize },
    #[error("{path}: type {ty:?} cannot be written in KV3 version {version}")]
    NotInVersion { path: Path, ty: WireType, version: u32 },
    #[error("{path}: a {ty:?} node is not a bool")]
    NotABool { path: Path, ty: WireType },
    #[error("{path}: a {ty:?} node is not a blob")]
    NotABlob { path: Path, ty: WireType },
    #[error("{path}: a {ty:?} node is not an object")]
    NotAnObject { path: Path, ty: WireType },
    #[error("{path}: the member exists already")]
    MemberExists { path: Path },
    #[error("{path}: the value nests deeper than {}", crate::MAX_DEPTH)]
    TooDeep { path: Path },
}
