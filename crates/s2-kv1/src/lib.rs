//! Valve's text KeyValues (KV1): lossless parse, byte-identical write, edits that touch only what they change.

mod doc;
mod encoding;
mod error;
mod lex;
mod parse;

pub use doc::{Block, Document, Options, Pair, Token, Value, MAX_DEPTH, MAX_LEN};
pub use encoding::Encoding;
pub use error::{EditError, Error, Result};
