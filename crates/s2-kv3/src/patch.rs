//! Number edits on a raw block in one call, with the edits that could not be made.

use std::collections::HashMap;

use crate::edit::Number;
use crate::error::{EditError, Result};
use crate::path::Path;
use crate::read::decode;

/// Why an edit was skipped.
#[derive(Debug, Clone, PartialEq)]
pub enum Skip {
    NotFound,
    NotANumber,
    /// The value cannot be stored in the node's type family without loss (a fraction in an integer).
    Lossy,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Patched {
    pub bytes: Vec<u8>,
    pub skipped: Vec<(Path, Skip)>,
}

/// Applies `edits` in order; the block keeps its version and compression.
/// An edit whose path comes again later is dropped, so only the last value for a path counts.
/// When the edits leave the document as it was, the original bytes come back untouched.
pub fn set_numbers(block: &[u8], edits: &[(Path, Number)]) -> Result<Patched> {
    let original = decode(block)?;
    let mut doc = original.clone();
    let mut skipped = Vec::new();
    let last: HashMap<&Path, usize> = edits.iter().enumerate().map(|(i, (path, _))| (path, i)).collect();
    for (i, (path, n)) in edits.iter().enumerate() {
        if last[path] != i {
            continue;
        }
        let skip = match doc.set_number(path, *n) {
            Ok(()) => continue,
            Err(EditError::NotANumber { .. }) => Skip::NotANumber,
            Err(EditError::Lossy { .. }) => Skip::Lossy,
            Err(_) => Skip::NotFound,
        };
        skipped.push((path.clone(), skip));
    }
    let bytes = if doc == original { block.to_vec() } else { doc.encode()? };
    Ok(Patched { bytes, skipped })
}
