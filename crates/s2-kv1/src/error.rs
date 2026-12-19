/// Parse failures. Lines count from 1.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("text is {len} bytes, more than the {max} allowed")]
    TooLarge { len: usize, max: usize },
    #[error("the parsed text would take more than the {max} bytes of memory allowed")]
    OverBudget { max: u64 },
    #[error("line {line}: blocks nest deeper than {max}")]
    TooDeep { line: usize, max: usize },
    #[error("line {line}: {what} is never closed")]
    Unclosed { line: usize, what: &'static str },
    #[error("line {line}: `}}` with no block to close")]
    StrayClose { line: usize },
    #[error("line {line}: expected a key, found {found}")]
    ExpectedKey { line: usize, found: &'static str },
    #[error("line {line}: the key has no value")]
    MissingValue { line: usize },
    #[error("line {line}: NUL byte")]
    Nul { line: usize },
    #[error("UTF-16 text has an odd number of bytes")]
    OddUtf16,
    #[error("UTF-16 text has an unpaired surrogate at byte {at}")]
    BadUtf16 { at: usize },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Failures of edits on a [`crate::Document`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EditError {
    #[error("{path:?}: no such key")]
    NotFound { path: Vec<String> },
    #[error("{path:?}: the value is a block, not text")]
    NotText { path: Vec<String> },
    #[error("{path:?}: the value is text, not a block")]
    NotABlock { path: Vec<String> },
    #[error("index {index} is past the {len} pairs")]
    Index { index: usize, len: usize },
    #[error("{0:?} would end its quotes early")]
    BadRaw(String),
    #[error("{0:?} has a NUL byte, which a file cannot hold")]
    Nul(String),
    #[error("blocks nested deeper than {max} levels cannot be read back")]
    TooDeep { max: usize },
    #[error("{0:?} has a quote, which text without escapes cannot hold")]
    Unquotable(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_name_the_line_and_the_path() {
        assert_eq!(Error::StrayClose { line: 3 }.to_string(), "line 3: `}` with no block to close");
        assert_eq!(Error::Unclosed { line: 9, what: "a block" }.to_string(), "line 9: a block is never closed");
        assert_eq!(EditError::NotFound { path: vec!["lang".into(), "x".into()] }.to_string(), "[\"lang\", \"x\"]: no such key");
    }
}
