use crate::file::Locfail;

/// Why a file yields nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("text is {len} bytes, more than the {max} allowed")]
    TooLarge { len: usize, max: usize },
    #[error("the game ignores this file: {0}")]
    Rejected(Reject),
}

/// What makes the engine skip a whole file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Reject {
    /// Not a UTF-8 BOM, not `"` as the first byte, not a UTF-16 LE BOM (also a file of one byte or none).
    #[error("it does not start with a byte order mark or a quote")]
    Encoding,
}

/// Edits the file cannot take; a refused edit leaves the file unchanged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EditError {
    #[error("{name:?}: no such token")]
    NotFound { name: String },
    #[error("pair {index} is past the {len} pairs")]
    Index { index: usize, len: usize },
    #[error("the value is not a closed quoted string")]
    NotQuoted,
    #[error("text with a NUL byte cannot be stored")]
    Nul,
    #[error("text of {len} bytes is longer than the {max} the game keeps")]
    TooLong { len: usize, max: usize },
    #[error("the game would read the edited file differently")]
    Unreadable,
    /// The edit makes the localizer log these `LOCFAIL`s, which the file did not have.
    #[error("the edit adds LOCFAIL {added:?}")]
    Locfail { added: Vec<Locfail> },
}
