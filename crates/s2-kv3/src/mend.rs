//! Reading what older tools wrote, and writing a block back in its own version and compression.

use crate::error::{Error, Result};
use crate::read::{decode_with, DecodeOptions, MAX_DEPTH};
use crate::types::{Compression, Document, Node, Val, Version};
use crate::write::EncodeOptions;

impl DecodeOptions {
    /// Accepts empty typed arrays, which older tools wrote and the game refuses; `max_heap_bytes` as given.
    pub const fn lenient(max_heap_bytes: Option<u64>) -> Self {
        DecodeOptions { max_heap_bytes, keep_empty_typed: true }
    }
}

impl Document {
    /// Whether any typed array in the tree is empty: the game rejects the whole block for one.
    pub fn has_empty_typed(&self) -> bool {
        empty_in_node(&self.root, 0)
    }

    /// The block in its own version, or v5 when a node only v5 has cannot be written in v4, and in its own compression unless `compression` is given.
    pub fn encode_kept(&self, compression: Option<Compression>) -> Result<Vec<u8>> {
        match self.encode_with(EncodeOptions { version: None, compression }) {
            Err(Error::NotInVersion { .. }) => self.encode_with(EncodeOptions { version: Some(Version::V5), compression }),
            other => other,
        }
    }
}

/// The block written again with its empty typed arrays made plain, keeping version and compression; `None` when it has none.
pub fn mended(block: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut doc = decode_with(block, DecodeOptions::lenient(None))?;
    if !doc.has_empty_typed() {
        return Ok(None);
    }
    doc.normalize();
    doc.encode_kept(None).map(Some)
}

// Deeper than MAX_DEPTH nothing is visited; decode never gives such a tree.
fn empty_in_node(n: &Node, depth: usize) -> bool {
    empty_in_val(&n.value, depth + 1)
}

fn empty_in_val(v: &Val, depth: usize) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    match v {
        Val::Typed(t) => t.items.is_empty() || t.items.iter().any(|i| empty_in_val(i, depth + 1)),
        Val::Array(a) => a.iter().any(|n| empty_in_node(n, depth)),
        Val::Object(m) => m.iter().any(|(_, n)| empty_in_node(n, depth)),
        _ => false,
    }
}
