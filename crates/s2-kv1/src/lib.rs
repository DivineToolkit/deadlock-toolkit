//! Valve's text KeyValues (KV1): lossless parse, byte-identical write, edits that touch only what they change.

mod cond;
mod doc;
mod edit;
mod encoding;
mod error;
mod lex;
mod parse;

pub use cond::{condition_holds, evaluate, Symbols};
pub use doc::{Block, Document, Options, Pair, Token, Value, DEFAULT_MAX_HEAP, MAX_DEPTH, MAX_DEPTH_LIMIT, MAX_LEN};
pub use edit::New;
pub use encoding::Encoding;
pub use error::{EditError, Error, Result};
