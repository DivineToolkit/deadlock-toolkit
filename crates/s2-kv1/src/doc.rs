//! The document: every pair with the bytes around it, so writing it back gives the original text.

use std::borrow::Cow;

use crate::cond::{condition_holds, Symbols};
use crate::encoding::Encoding;
use crate::error::{Error, Result};

/// Deepest nesting of blocks accepted by default.
pub const MAX_DEPTH: usize = 64;
/// Deepest nesting ever accepted: `Options::max_depth` is clamped to it, so the parser's recursion fits a 2 MiB stack.
pub const MAX_DEPTH_LIMIT: usize = 128;
/// Estimated heap a parse may build by default, in bytes; the game's largest file needs a few MiB.
pub const DEFAULT_MAX_HEAP: u64 = 256 << 20;
/// Largest file accepted by default, in bytes.
pub const MAX_LEN: usize = 64 << 20;

/// How to parse: bounds, and whether a backslash in quotes escapes the next byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Options {
    pub max_len: usize,
    /// Clamped to [`MAX_DEPTH_LIMIT`].
    pub max_depth: usize,
    /// Estimated bytes of heap the parsed tree may take, counted while parsing.
    pub max_heap_bytes: u64,
    /// On for the game's files; off for files that end quoted paths with a backslash (`"\cfg\"`).
    pub escapes: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { max_len: MAX_LEN, max_depth: MAX_DEPTH, max_heap_bytes: DEFAULT_MAX_HEAP, escapes: true }
    }
}

impl Options {
    #[must_use]
    pub fn with_max_len(mut self, max_len: usize) -> Self {
        self.max_len = max_len;
        self
    }

    #[must_use]
    pub fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = max_depth;
        self
    }

    #[must_use]
    pub fn with_max_heap_bytes(mut self, max_heap_bytes: u64) -> Self {
        self.max_heap_bytes = max_heap_bytes;
        self
    }

    #[must_use]
    pub fn with_escapes(mut self, escapes: bool) -> Self {
        self.escapes = escapes;
        self
    }
}

/// A key or a text value as written: quoted with its escapes, or bare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub(crate) raw: Vec<u8>,
    pub(crate) escapes: bool,
}

impl Token {
    /// The bytes in the file, quotes included.
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    pub fn is_quoted(&self) -> bool {
        self.raw.first() == Some(&b'"')
    }

    /// The bytes between the quotes, escapes not applied.
    pub fn inner(&self) -> &[u8] {
        if self.is_quoted() {
            self.raw.get(1..self.raw.len().saturating_sub(1)).unwrap_or_default()
        } else {
            &self.raw
        }
    }

    /// The text. With escapes, the engine's `\"`, `\'`, `\?`, `\\`, `\a`, `\b`, `\f`, `\n`, `\r`, `\t` and `\v` in
    /// quotes are unescaped and other backslashes kept as written. Bytes that are not UTF-8 become U+FFFD.
    pub fn text(&self) -> Cow<'_, str> {
        let inner = self.inner();
        if !self.is_quoted() || !self.escapes || !inner.contains(&b'\\') {
            return String::from_utf8_lossy(inner);
        }
        let mut out = Vec::with_capacity(inner.len());
        let mut i = 0;
        while let Some(&b) = inner.get(i) {
            let next = inner.get(i + 1).copied();
            let plain = match (b, next) {
                (b'\\', Some(c @ (b'"' | b'\'' | b'?' | b'\\'))) => Some(c),
                (b'\\', Some(b'a')) => Some(0x07),
                (b'\\', Some(b'b')) => Some(0x08),
                (b'\\', Some(b'f')) => Some(0x0C),
                (b'\\', Some(b'n')) => Some(b'\n'),
                (b'\\', Some(b'r')) => Some(b'\r'),
                (b'\\', Some(b't')) => Some(b'\t'),
                (b'\\', Some(b'v')) => Some(0x0B),
                _ => None,
            };
            match plain {
                Some(c) => {
                    out.push(c);
                    i += 2;
                }
                None => {
                    out.push(b);
                    i += 1;
                }
            }
        }
        Cow::Owned(String::from_utf8_lossy(&out).into_owned())
    }
}

/// A condition such as `[$WIN32]`, with the bytes before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cond {
    pub(crate) gap: Vec<u8>,
    pub(crate) raw: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(Token),
    Block(Block),
}

/// `key value`, `key [$COND] value` or `key value [$COND]`, with the whitespace and comments before the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub(crate) lead: Vec<u8>,
    pub(crate) key: Token,
    pub(crate) pre: Option<Cond>,
    pub(crate) gap: Vec<u8>,
    pub(crate) value: Value,
    pub(crate) post: Option<Cond>,
}

impl Pair {
    pub fn key(&self) -> Cow<'_, str> {
        self.key.text()
    }

    pub fn key_token(&self) -> &Token {
        &self.key
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    /// The value's text, `None` for a block.
    pub fn text(&self) -> Option<Cow<'_, str>> {
        match &self.value {
            Value::Text(t) => Some(t.text()),
            Value::Block(_) => None,
        }
    }

    pub fn block(&self) -> Option<&Block> {
        match &self.value {
            Value::Block(b) => Some(b),
            Value::Text(_) => None,
        }
    }

    pub fn block_mut(&mut self) -> Option<&mut Block> {
        match &mut self.value {
            Value::Block(b) => Some(b),
            Value::Text(_) => None,
        }
    }

    /// The condition on the pair, such as `[$WIN32]`.
    pub fn condition(&self) -> Option<Cow<'_, str>> {
        self.pre.as_ref().or(self.post.as_ref()).map(|c| String::from_utf8_lossy(&c.raw))
    }

    /// Whether the engine keeps the pair: the condition after a text value decides, else the one after the key; a
    /// condition that does not parse drops the pair.
    pub fn holds(&self, symbols: &Symbols) -> bool {
        self.post.as_ref().or(self.pre.as_ref()).is_none_or(|c| condition_holds(&String::from_utf8_lossy(&c.raw), symbols) == Some(true))
    }

    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.lead);
        out.extend_from_slice(&self.key.raw);
        if let Some(c) = &self.pre {
            out.extend_from_slice(&c.gap);
            out.extend_from_slice(&c.raw);
        }
        out.extend_from_slice(&self.gap);
        match &self.value {
            Value::Text(t) => out.extend_from_slice(&t.raw),
            Value::Block(b) => {
                out.push(b'{');
                b.write(out);
                out.push(b'}');
            }
        }
        if let Some(c) = &self.post {
            out.extend_from_slice(&c.gap);
            out.extend_from_slice(&c.raw);
        }
    }
}

/// One level of the file's indentation (up to 8 bytes of spaces or tabs), for blocks that have no pair to copy it from.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Unit {
    len: u8,
    bytes: [u8; 8],
}

impl Unit {
    pub(crate) fn new(bytes: &[u8]) -> Option<Self> {
        let mut unit = Unit::default();
        let ok = !bytes.is_empty() && bytes.len() <= unit.bytes.len() && bytes.iter().all(|&b| b == b' ' || b == b'\t');
        ok.then(|| {
            unit.bytes[..bytes.len()].copy_from_slice(bytes);
            unit.len = bytes.len() as u8;
            unit
        })
    }

    /// The step, a tab when no file has shown one.
    pub(crate) fn bytes(&self) -> &[u8] {
        if self.len == 0 {
            b"\t"
        } else {
            &self.bytes[..usize::from(self.len)]
        }
    }
}

/// Pairs in file order, duplicates kept, and the bytes before the closing `}` (or the end of the file).
#[derive(Debug, Clone)]
pub struct Block {
    pub(crate) pairs: Vec<Pair>,
    pub(crate) end: Vec<u8>,
    pub(crate) top: bool,
    pub(crate) escapes: bool,
    /// Blocks around this one; the top level is 0.
    pub(crate) depth: u8,
    pub(crate) unit: Unit,
}

// Layout hints are not part of what a block holds.
impl PartialEq for Block {
    fn eq(&self, other: &Self) -> bool {
        self.pairs == other.pairs && self.end == other.end && self.top == other.top && self.escapes == other.escapes
    }
}

impl Eq for Block {}

impl Block {
    pub fn pairs(&self) -> &[Pair] {
        &self.pairs
    }

    /// The pairs, to edit in place; use [`Block::insert`] and [`Block::remove`] to add or drop one.
    pub fn pairs_mut(&mut self) -> &mut [Pair] {
        &mut self.pairs
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Pair> {
        self.pairs.iter()
    }

    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// Index of the first pair named `key`, ignoring ASCII case as the engine does.
    pub fn position(&self, key: &str) -> Option<usize> {
        self.pairs.iter().position(|p| p.key().eq_ignore_ascii_case(key))
    }

    pub fn get(&self, key: &str) -> Option<&Pair> {
        self.position(key).map(|i| &self.pairs[i])
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Pair> {
        self.position(key).map(|i| &mut self.pairs[i])
    }

    /// Every pair named `key`, in file order.
    pub fn get_all<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Pair> + 'a {
        self.pairs.iter().filter(move |p| p.key().eq_ignore_ascii_case(key))
    }

    /// The text of the first pair named `key`.
    pub fn text(&self, key: &str) -> Option<Cow<'_, str>> {
        self.get(key).and_then(Pair::text)
    }

    pub(crate) fn set_unit(&mut self, unit: Unit) {
        self.unit = unit;
        for p in &mut self.pairs {
            if let Value::Block(b) = &mut p.value {
                b.set_unit(unit);
            }
        }
    }

    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        for p in &self.pairs {
            p.write(out);
        }
        out.extend_from_slice(&self.end);
    }
}

impl<'a> IntoIterator for &'a Block {
    type Item = &'a Pair;
    type IntoIter = std::slice::Iter<'a, Pair>;

    fn into_iter(self) -> Self::IntoIter {
        self.pairs.iter()
    }
}

/// A parsed file: its encoding and its top-level pairs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    encoding: Encoding,
    root: Block,
}

impl Document {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        Self::parse_with(bytes, Options::default())
    }

    pub fn parse_with(bytes: &[u8], options: Options) -> Result<Self> {
        if bytes.len() > options.max_len {
            return Err(Error::TooLarge { len: bytes.len(), max: options.max_len });
        }
        let (encoding, body) = Encoding::decode(bytes)?;
        let root = crate::parse::top(&body, options)?;
        Ok(Document { encoding, root })
    }

    /// The file's bytes: identical to the parsed input until something is edited.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut body = Vec::new();
        self.root.write(&mut body);
        let mut out = Vec::with_capacity(body.len() + 3);
        self.encoding.encode(&body, &mut out);
        out
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    pub fn root(&self) -> &Block {
        &self.root
    }

    pub fn root_mut(&mut self) -> &mut Block {
        &mut self.root
    }

    /// The pair at `path`, one key per level, each the first match ignoring ASCII case.
    pub fn get(&self, path: &[&str]) -> Option<&Pair> {
        let (last, parents) = path.split_last()?;
        let mut block = &self.root;
        for key in parents {
            block = block.get(key)?.block()?;
        }
        block.get(last)
    }

    pub fn get_mut(&mut self, path: &[&str]) -> Option<&mut Pair> {
        let (last, parents) = path.split_last()?;
        let mut block = &mut self.root;
        for key in parents {
            block = block.get_mut(key)?.block_mut()?;
        }
        block.get_mut(last)
    }

    /// The text at `path`.
    pub fn text(&self, path: &[&str]) -> Option<Cow<'_, str>> {
        self.get(path).and_then(Pair::text)
    }
}
