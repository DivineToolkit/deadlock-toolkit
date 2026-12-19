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
}

pub type Result<T> = std::result::Result<T, VpkError>;
