use std::fmt;
use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum VpkError {
    #[error("io error: {0}")]
    Io(#[from] io::Error),
    #[error("not a VPK file (signature {0:#010x})")]
    BadSignature(u32),
    #[error("unsupported VPK version {0}")]
    UnsupportedVersion(u32),
    #[error("VPK file is truncated")]
    Truncated,
    #[error("corrupt VPK tree: {0}")]
    BadTree(&'static str),
    #[error("dir file must be named *_dir.vpk: {}", .0.display())]
    BadDirName(PathBuf),
    #[error("data archive not found: {}", .0.display())]
    MissingArchive(PathBuf),
    #[error("crc mismatch for {path}: expected {expected:#010x}, got {actual:#010x}")]
    CrcMismatch { path: String, expected: u32, actual: u32 },
    #[error("bad path inside VPK: {path:?}")]
    BadPath { path: String },
    #[error("path is not lowercase, the game cannot find it: {path}")]
    NotLowercase { path: String },
    #[error("{part} of {path} is {len} characters, the game allows {max}")]
    NameTooLong { path: String, part: NamePart, len: usize, max: usize },
    #[error("{what} is {size} bytes, the game reads at most {max}")]
    TooLarge { what: String, size: u64, max: u64 },
    #[error("entry {path} belongs to a different archive")]
    ForeignEntry { path: String },
    #[error("the writer failed earlier, no archive can be written from it")]
    WriterFailed,
}

/// Which tree string broke a length limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamePart {
    Extension,
    Directory,
    FileName,
}

impl fmt::Display for NamePart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NamePart::Extension => "the extension",
            NamePart::Directory => "the directory",
            NamePart::FileName => "the file name",
        })
    }
}

pub type Result<T> = std::result::Result<T, VpkError>;
