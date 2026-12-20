//! Source 2 localization files (`resource/localization/**/*_<language>.txt`), read the way the engine's localizer
//! reads them and edited without touching any other byte.
//!
//! The localizer does not use KeyValues: it has its own small reader. It takes the pairs of the first block whose
//! value is `{` (the key name is free), then the pairs of its `Tokens` block, and stops at the first `}` there.
//! Keys and values are quoted with three escapes (`\n`, `\"`, `\\`); a bare word ends the file early. Token names
//! are case-insensitive, lose their `:n` / `:l` suffix, and a later pair with the same name replaces the value.
//! [`LocFile`] reports every pair with what became of it, why reading stopped, and what the engine would log or
//! die on, so a tool can refuse to write a file the game would not read as meant.

mod edit;
mod error;
mod file;
mod lang;
mod scan;
mod variant;

pub use error::{EditError, Error, Reject};
pub use file::{Diagnostic, Drop, Fatal, Fate, Flags, Issue, Layers, LocFile, Locfail, Options, Pair, Stop, Token, MAX_LEN};
pub use s2_kv1::Symbols;

/// How a file stores its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Encoding {
    /// No byte order mark: the first byte is `"`.
    Utf8,
    Utf8Bom,
    /// Little-endian UTF-16 with a byte order mark.
    Utf16Le,
}

/// The language of a file from its name: `citadel_main_german.txt` -> `german`.
pub fn language_of(file_name: &str) -> Option<&str> {
    let name = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    stem.rsplit_once('_').map(|(_, l)| l).filter(|l| !l.is_empty())
}
