//! The text of a compiled style: a lossless scan into rules, at-rules, declarations and `url(...)` references,
//! span edits that keep every other byte, and the engine's define replacement over the styles a panel loads.
//!
//! The scan follows `CStyleFile::BLoadFromBuffer` (`sub_180162FC0`) and its tokenizer (`sub_180148F10`).
//! Whitespace and comments (`/* */`, `//` to the end of the line) are skipped before each token. A token runs to a
//! stop byte outside quotes (`"` or `'`); a `\` is dropped and must be followed by `\`, or by a quote inside quotes.
//! The engine reads each token into a fixed buffer: 2,048 bytes for a top-level token (a selector), 4,096 for a
//! declaration name or value, 1,024 for an `@define` name or value and the other at-rule tokens; the scan refuses a
//! token that does not fit with its terminator. At the top level a token is `@define name: value;`,
//! `@import url(..);`, `@keyframes 'name'{ frame{..} .. }` or a rule's selector and block. Inside a block each
//! declaration is `name: value;`. Every one of these failures drops the whole stylesheet in the engine
//! (`Missing colon`, `Failed to parse property value`, `Missing semicolon` on the last declaration too, an
//! unsupported at-rule, an `@define` name outside `[-0-9A-Za-z_]`, a keyframes name not in `'`, a keyframe selector
//! not `from`, `to` or `N%`, junk at the end), and the scan refuses the same, as it refuses a NUL byte.
//!
//! A scan that succeeds does not prove the engine loads the file: selectors are not parsed (`Found no selectors`,
//! `sub_180165DD0`), and an `@import` of a file that does not load, of itself, or of a style already loaded for the
//! panel fails it too. [`Sheet::load`] checks the imports and the define replacement.
//!
//! Value checks live in [`check_value`]: partial, for the value kinds traced in `panorama.dll`. A value the
//! property's parser refuses only drops that declaration (`Invalid value for property`), not the stylesheet, as
//! does an unknown property name.

use std::ops::Range;

mod check;
pub(crate) use check::url as url_value;
pub use check::{check_value, is_word, substitute, words, Check, Overflow, COLOR_NAMES, DEFINE_CAP, VALUE_CAP};

/// Why a text is not a stylesheet the engine loads.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum StyleError {
    #[error("at {at}: unsupported at-rule {name:?} (the engine drops the stylesheet)")]
    UnknownAtRule { at: usize, name: String },
    #[error("at {at}: a selector with no block")]
    Selector { at: usize },
    #[error("at {at}: a declaration with no ':'")]
    Declaration { at: usize },
    /// `Missing semicolon`: every declaration ends with `;`, the last one too.
    #[error("at {at}: a declaration with no ';'")]
    MissingSemicolon { at: usize },
    /// `Failed to parse property value`.
    #[error("at {at}: an empty value")]
    EmptyValue { at: usize },
    #[error("at {at}: a block that is never closed")]
    Unclosed { at: usize },
    #[error("at {at}: an unexpected {found:?}")]
    Unexpected { at: usize, found: char },
    #[error("at {at}: a quote that is never closed")]
    Quote { at: usize },
    /// A `\` not followed by `\`, or by a quote inside quotes.
    #[error("at {at}: a '\\' the engine does not read (only '\\\\', or a quote inside quotes)")]
    Escape { at: usize },
    /// The token does not fit the engine's buffer.
    #[error("at {at}: a token longer than the engine reads ({max} bytes)")]
    TokenTooLong { at: usize, max: usize },
    #[error("at {at}: an @define name outside [-0-9A-Za-z_]")]
    DefineName { at: usize },
    #[error("at {at}: a @keyframes name not in single quotes")]
    KeyframesName { at: usize },
    #[error("at {at}: a keyframe selector not from, to or N%")]
    Frame { at: usize },
    #[error("at {at}: an @import that is not one url(..) token")]
    ImportUrl { at: usize },
    /// `An error occurred while replacing defines`.
    #[error("at {at}: the define replacement does not fit the engine's buffer")]
    Replace { at: usize },
    /// An import the engine cannot load, or a style of [`load_styles`] that does not load.
    #[error("style {path:?}: {reason}")]
    Import { path: String, reason: String },
    #[error("edit {0:?} is not a value, url or define span of this text")]
    NotASpan(Range<usize>),
    #[error("edits overlap at {0}")]
    Overlap(usize),
    #[error("url target {target:?}: {reason}")]
    Target { target: String, reason: String },
}

/// What a top-level item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ItemKind {
    /// `selectors{declarations}`.
    Rule,
    /// `@define name: value;`
    Define,
    /// `@import url("...");`
    Import,
    /// `@keyframes 'name'{ frame{declarations} ... }`
    Keyframes,
}

/// One `name: value` of a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    /// From the name to the end, `;` included.
    pub span: Range<usize>,
    pub name: Range<usize>,
    /// The value, trimmed of whitespace at both ends.
    pub value: Range<usize>,
}

/// A selector (or a keyframe's `0%`, `from`) and its block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// The selector text, trimmed.
    pub selector: Range<usize>,
    /// From the selector to the closing `}`.
    pub span: Range<usize>,
    pub declarations: Vec<Declaration>,
}

/// One top-level item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: ItemKind,
    /// The whole item, from its first byte to its `;` or closing `}`.
    pub span: Range<usize>,
    /// A rule's selector, a define's or keyframes' name, an import's `url(..)`.
    pub head: Range<usize>,
    /// A define's value, trimmed.
    pub value: Option<Range<usize>>,
    /// A rule's block, or a keyframes' frames.
    pub blocks: Vec<Block>,
}

/// One `url(...)`: the span of its text (inside the quotes, if any) and the item it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlRef {
    pub span: Range<usize>,
    pub item: usize,
    /// The declaration's name span, when the URL is in a declaration.
    pub property: Option<Range<usize>>,
}

/// A scanned stylesheet: spans into its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet<'a> {
    text: &'a str,
    items: Vec<Item>,
}

// Token buffers of the engine, terminator included.
const TOP_CAP: usize = 2048;
const AT_CAP: usize = 1024;

const AT_STOPS: &[u8] = b" ;{}:";

fn is_space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | b' ')
}

struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.at).copied()
    }

    // Whitespace and comments.
    fn trivia(&mut self) {
        loop {
            while self.peek().is_some_and(is_space) {
                self.at += 1;
            }
            match (self.peek(), self.b.get(self.at + 1)) {
                (Some(b'/'), Some(b'*')) => {
                    let rest = &self.b[self.at + 2..];
                    self.at = rest.windows(2).position(|w| w == b"*/").map_or(self.b.len(), |n| self.at + 2 + n + 2);
                }
                (Some(b'/'), Some(b'/')) => {
                    let rest = &self.b[self.at..];
                    self.at = rest.iter().position(|&c| c == b'\n').map_or(self.b.len(), |n| self.at + n + 1);
                }
                _ => return,
            }
        }
    }

    // A token as `sub_180148F10` reads it from here: up to a byte of `stops` outside quotes (whitespace too when
    // `space` is set; the stop is not taken). Returns the end and the bytes the engine stores, at most `cap - 1`.
    fn token(&mut self, stops: &[u8], space: bool, cap: usize) -> Result<(usize, Vec<u8>), StyleError> {
        let start = self.at;
        let (mut single, mut double, mut escaped) = (false, false, false);
        let mut quote_at = start;
        let mut out = Vec::new();
        let store = |out: &mut Vec<u8>, c: u8| {
            if out.len() + 1 >= cap {
                return Err(StyleError::TokenTooLong { at: start, max: cap - 1 });
            }
            out.push(c);
            Ok(())
        };
        while let Some(c) = self.peek() {
            if c == b'\\' {
                if escaped {
                    store(&mut out, c)?;
                }
                escaped = !escaped;
                self.at += 1;
                continue;
            }
            if escaped {
                if !(single || double) || !matches!(c, b'"' | b'\'') {
                    return Err(StyleError::Escape { at: self.at - 1 });
                }
                escaped = false;
            } else if c == b'\'' && !double {
                single = !single;
                quote_at = self.at;
            } else if c == b'"' && !single {
                double = !double;
                quote_at = self.at;
            } else if !single && !double && (stops.contains(&c) || space && is_space(c)) {
                return Ok((self.at, out));
            }
            store(&mut out, c)?;
            self.at += 1;
        }
        if escaped {
            return Err(StyleError::Escape { at: self.at - 1 });
        }
        if single || double {
            return Err(StyleError::Quote { at: quote_at });
        }
        Ok((self.at, out))
    }

    fn semicolon(&mut self) -> Result<(), StyleError> {
        self.trivia();
        match self.peek() {
            Some(b';') => {
                self.at += 1;
                Ok(())
            }
            found => Err(StyleError::Unexpected { at: self.at, found: found.map_or('\0', char::from) }),
        }
    }
}

fn trim(b: &[u8], mut r: Range<usize>) -> Range<usize> {
    while r.start < r.end && is_space(b[r.start]) {
        r.start += 1;
    }
    while r.end > r.start && is_space(b[r.end - 1]) {
        r.end -= 1;
    }
    r
}

// `from`, `to`, or `N%` read up to ` ,);` (`sub_1801638F0`).
fn frame_ok(sel: &[u8]) -> bool {
    if sel.eq_ignore_ascii_case(b"from") || sel.eq_ignore_ascii_case(b"to") {
        return true;
    }
    let n = sel.iter().position(|c| b" ,);".contains(c)).unwrap_or(sel.len());
    let Some((b'%', num)) = sel[..n].split_last() else { return false };
    if num.is_empty() || num.len() > 31 {
        return false;
    }
    let digits = num.strip_prefix(b"-").unwrap_or(num);
    digits.iter().all(|&c| c.is_ascii_digit() || c == b'.') && digits.iter().filter(|&&c| c == b'.').count() <= 1
}

impl<'a> Sheet<'a> {
    /// Scans a style body; refuses what the engine's tokenizer and loader refuse as a whole file.
    pub fn scan(text: &'a str) -> Result<Self, StyleError> {
        let b = text.as_bytes();
        if let Some(at) = b.iter().position(|&c| c == 0) {
            return Err(StyleError::Unexpected { at, found: '\0' });
        }
        let mut c = Cursor { b, at: 0 };
        let mut items = Vec::new();
        loop {
            c.trivia();
            let start = c.at;
            let Some(first) = c.peek() else { break };
            match first {
                b'@' => items.push(Self::at_rule(&mut c)?),
                b';' | b'{' | b'}' => return Err(StyleError::Unexpected { at: start, found: char::from(first) }),
                _ => {
                    let (end, _) = c.token(b";{}", false, TOP_CAP)?;
                    if c.peek() != Some(b'{') {
                        return Err(StyleError::Selector { at: start });
                    }
                    let block = Self::block(&mut c, trim(b, start..end))?;
                    items.push(Item { kind: ItemKind::Rule, span: start..block.span.end, head: block.selector.clone(), value: None, blocks: vec![block] });
                }
            }
        }
        Ok(Self { text, items })
    }

    fn at_rule(c: &mut Cursor<'_>) -> Result<Item, StyleError> {
        let start = c.at;
        let b = c.b;
        let (name_end, name) = c.token(b" ;{}", true, TOP_CAP)?;
        let kind = match name.to_ascii_lowercase().as_slice() {
            b"@define" => ItemKind::Define,
            b"@import" => ItemKind::Import,
            b"@keyframes" => ItemKind::Keyframes,
            _ => return Err(StyleError::UnknownAtRule { at: start, name: String::from_utf8_lossy(&b[start..name_end]).into_owned() }),
        };
        c.trivia();
        let head_start = c.at;
        let (head_end, head) = c.token(AT_STOPS, true, AT_CAP)?;
        let head_span = head_start..head_end;
        match kind {
            ItemKind::Define => {
                // The engine checks the name as cut to 255 bytes.
                let checked = &head[..head.len().min(255)];
                if head.is_empty() || !checked.iter().all(|&x| is_word(x)) {
                    return Err(StyleError::DefineName { at: head_start });
                }
                c.trivia();
                if c.peek() != Some(b':') {
                    return Err(StyleError::Declaration { at: head_start });
                }
                c.at += 1;
                c.trivia();
                let value_start = c.at;
                let (value_end, _) = c.token(b";{}", false, AT_CAP)?;
                if value_end == value_start {
                    return Err(StyleError::EmptyValue { at: value_start });
                }
                c.semicolon()?;
                Ok(Item { kind, span: start..c.at, head: head_span, value: Some(trim(b, value_start..value_end)), blocks: Vec::new() })
            }
            ItemKind::Import => {
                let ok = head.ends_with(b")") && std::str::from_utf8(&head).is_ok_and(|h| matches!(url_value(h), Check::Valid));
                if !ok {
                    return Err(StyleError::ImportUrl { at: head_start });
                }
                c.semicolon()?;
                Ok(Item { kind, span: start..c.at, head: head_span, value: None, blocks: Vec::new() })
            }
            _ => {
                let quoted = head.len() >= 3 && head.first() == Some(&b'\'') && head.last() == Some(&b'\'');
                if !quoted {
                    return Err(StyleError::KeyframesName { at: head_start });
                }
                c.trivia();
                if c.peek() != Some(b'{') {
                    return Err(StyleError::Selector { at: head_start });
                }
                c.at += 1;
                let mut frames = Vec::new();
                loop {
                    c.trivia();
                    match c.peek() {
                        None => return Err(StyleError::Unclosed { at: start }),
                        Some(b'}') => {
                            c.at += 1;
                            return Ok(Item { kind, span: start..c.at, head: head_span, value: None, blocks: frames });
                        }
                        Some(x) => {
                            let s = c.at;
                            let (e, sel) = c.token(AT_STOPS, true, AT_CAP)?;
                            if e == s {
                                return Err(StyleError::Unexpected { at: s, found: char::from(x) });
                            }
                            if !frame_ok(&sel) {
                                return Err(StyleError::Frame { at: s });
                            }
                            c.trivia();
                            if c.peek() != Some(b'{') {
                                return Err(StyleError::Selector { at: s });
                            }
                            frames.push(Self::block(c, s..e)?);
                        }
                    }
                }
            }
        }
    }

    // At `{`: the declarations up to the matching `}` (`sub_1801671F0`).
    fn block(c: &mut Cursor<'_>, selector: Range<usize>) -> Result<Block, StyleError> {
        let b = c.b;
        let open = c.at;
        c.at += 1;
        let mut declarations = Vec::new();
        loop {
            c.trivia();
            let start = c.at;
            match c.peek() {
                None => return Err(StyleError::Unclosed { at: open }),
                Some(b'}') => {
                    c.at += 1;
                    return Ok(Block { span: selector.start..c.at, selector, declarations });
                }
                Some(_) => {
                    let (name_end, _) = c.token(AT_STOPS, true, VALUE_CAP)?;
                    if name_end == start {
                        return Err(StyleError::Declaration { at: start });
                    }
                    c.trivia();
                    if c.peek() != Some(b':') {
                        return Err(StyleError::Declaration { at: start });
                    }
                    c.at += 1;
                    c.trivia();
                    let value_start = c.at;
                    let (value_end, _) = c.token(b";{}", false, VALUE_CAP)?;
                    if value_end == value_start {
                        return Err(StyleError::EmptyValue { at: value_start });
                    }
                    match c.peek() {
                        Some(b';') => c.at += 1,
                        Some(b'}') => return Err(StyleError::MissingSemicolon { at: c.at }),
                        Some(x) => return Err(StyleError::Unexpected { at: c.at, found: char::from(x) }),
                        None => return Err(StyleError::Unclosed { at: open }),
                    }
                    declarations.push(Declaration { span: start..c.at, name: start..name_end, value: trim(b, value_start..value_end) });
                }
            }
        }
    }

    pub fn text(&self) -> &'a str {
        self.text
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The text of a span.
    pub fn get(&self, span: &Range<usize>) -> &'a str {
        self.text.get(span.clone()).unwrap_or_default()
    }

    /// The text again, written from the scanned parts and the trivia between them.
    pub fn write(&self) -> String {
        let mut out = String::with_capacity(self.text.len());
        let mut at = 0;
        let put = |out: &mut String, r: &Range<usize>, at: &mut usize| {
            out.push_str(self.get(&(*at..r.start)));
            out.push_str(self.get(r));
            *at = r.end;
        };
        for item in &self.items {
            if item.kind != ItemKind::Rule {
                put(&mut out, &item.head, &mut at);
            }
            if let Some(v) = &item.value {
                put(&mut out, v, &mut at);
            }
            for block in &item.blocks {
                put(&mut out, &block.selector, &mut at);
                for d in &block.declarations {
                    put(&mut out, &d.name, &mut at);
                    put(&mut out, &d.value, &mut at);
                    put(&mut out, &(d.value.end..d.span.end), &mut at);
                }
                put(&mut out, &(at..block.span.end), &mut at);
            }
            put(&mut out, &(at..item.span.end), &mut at);
        }
        out.push_str(self.get(&(at..self.text.len())));
        out
    }

    /// Every declaration with the index of its item, keyframes' frames included, in order.
    pub fn declarations(&self) -> impl Iterator<Item = (usize, &Block, &Declaration)> + '_ {
        self.items.iter().enumerate().flat_map(|(i, item)| item.blocks.iter().flat_map(move |b| b.declarations.iter().map(move |d| (i, b, d))))
    }

    /// Every `url(...)` in order: in declaration values, define values and import preludes.
    pub fn urls(&self) -> Vec<UrlRef> {
        let mut out = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            if item.kind == ItemKind::Import {
                out.extend(urls_in(self.text, item.head.clone()).into_iter().map(|span| UrlRef { span, item: i, property: None }));
            }
            if let Some(v) = &item.value {
                out.extend(urls_in(self.text, v.clone()).into_iter().map(|span| UrlRef { span, item: i, property: None }));
            }
            for b in &item.blocks {
                for d in &b.declarations {
                    out.extend(urls_in(self.text, d.value.clone()).into_iter().map(|span| UrlRef { span, item: i, property: Some(d.name.clone()) }));
                }
            }
        }
        out
    }

    /// The `@define`s of this sheet, name and value as written, in order.
    pub fn defines(&self) -> Vec<(&'a str, &'a str)> {
        self.items.iter().filter(|i| i.kind == ItemKind::Define).filter_map(|i| Some((self.get(&i.head), self.get(i.value.as_ref()?)))).collect()
    }

    /// The first declaration of `property` in the rule whose selector is exactly `selector`.
    pub fn find(&self, selector: &str, property: &str) -> Option<&Declaration> {
        self.items
            .iter()
            .filter(|i| i.kind == ItemKind::Rule)
            .flat_map(|i| &i.blocks)
            .filter(|b| self.get(&b.selector) == selector)
            .flat_map(|b| &b.declarations)
            .find(|d| self.get(&d.name).eq_ignore_ascii_case(property))
    }

    /// Replaces spans of this text, each a declaration or define value or a URL's text, and scans the result.
    /// Every other byte stays.
    pub fn replace(&self, edits: &[(Range<usize>, &str)]) -> Result<String, StyleError> {
        let urls = self.urls();
        let editable = |r: &Range<usize>| {
            self.declarations().any(|(_, _, d)| d.value == *r) || self.items.iter().any(|i| i.value.as_ref() == Some(r)) || urls.iter().any(|u| u.span == *r)
        };
        let mut sorted: Vec<&(Range<usize>, &str)> = edits.iter().collect();
        sorted.sort_by_key(|e| e.0.start);
        let mut out = String::with_capacity(self.text.len());
        let mut at = 0;
        for (r, with) in sorted {
            if !editable(r) {
                return Err(StyleError::NotASpan(r.clone()));
            }
            if r.start < at {
                return Err(StyleError::Overlap(r.start));
            }
            out.push_str(self.get(&(at..r.start)));
            out.push_str(with);
            at = r.end;
        }
        out.push_str(self.get(&(at..self.text.len())));
        Sheet::scan(&out)?;
        Ok(out)
    }
}

// The text spans of `url(...)` inside a range: inside the quotes, or trimmed when unquoted.
fn urls_in(text: &str, range: Range<usize>) -> Vec<Range<usize>> {
    let Some(part) = text.get(range.clone()) else { return Vec::new() };
    crate::link::style_urls(part).into_iter().map(|u| u.span.start + range.start..u.span.end + range.start).collect()
}

// A token's text as the engine stores it: each escaping `\` dropped.
fn stored(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        out.push(if ch == '\\' { chars.next().unwrap_or('\\') } else { ch });
    }
    out
}

/// A style as the engine keeps it once loaded (`CStyleFile`): its `@define`s, values already replaced, the styles
/// it imports, and each declaration's value after define replacement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Loaded {
    /// The resource path it was loaded as (`panorama/styles/x.vcss`).
    pub path: String,
    /// Name and value; a later define of a name replaces the value in place.
    pub defines: Vec<(String, String)>,
    pub imports: Vec<Loaded>,
    /// Each declaration's value after define replacement, in [`Sheet::declarations`] order.
    pub values: Vec<String>,
}

// Resource path -> body text.
type Source<'s> = dyn Fn(&str) -> Option<String> + 's;

// Nested imports, and styles loaded under one call, at most.
const MAX_IMPORT_DEPTH: usize = 32;
const MAX_LOADS: usize = 4096;

impl Loaded {
    // A style's define tables in the order `sub_180166F70` walks them: its own, then each import's, depth first.
    fn passes<'s>(&'s self, out: &mut Vec<&'s [(String, String)]>) {
        out.push(&self.defines);
        for i in &self.imports {
            i.passes(out);
        }
    }

    // What the engine keeps of a style for later replacements: no values.
    fn defines_only(&self) -> Loaded {
        Loaded { path: self.path.clone(), defines: self.defines.clone(), imports: self.imports.iter().map(Loaded::defines_only).collect(), values: Vec::new() }
    }
}

// `value` replaced as `sub_1801671F0` / `sub_1801634C0` do: the style being read (its defines so far and its
// imports), then the styles loaded before it, latest first.
fn replace(value: &str, cap: usize, own: &Loaded, stack: &[Loaded]) -> Result<String, Overflow> {
    let mut passes = Vec::new();
    own.passes(&mut passes);
    for s in stack.iter().rev() {
        s.passes(&mut passes);
    }
    let mut out = value.to_owned();
    for p in passes {
        if !p.is_empty() {
            out = substitute(&out, cap, |n| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str()))?;
        }
    }
    Ok(out)
}

/// Where a style is loaded: its resource path, the styles the panel loaded before it in load order (a layout's
/// earlier `STYLES` includes, from [`load_styles`]), and where imported styles are read from (resource path ->
/// body text).
pub struct Scope<'s> {
    pub path: &'s str,
    pub stack: &'s [Loaded],
    pub source: &'s dyn Fn(&str) -> Option<String>,
}

/// Why the engine drops a declaration, as far as the crate can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Dropped {
    /// The property's parser refuses the value, defines replaced.
    Invalid(&'static str),
    /// Checked without a scope: refused as written, but this word may be a define of a style loaded before this
    /// one or of an import, which would change the value.
    Outside(String),
}

impl<'a> Sheet<'a> {
    /// Loads this sheet as the engine does after the styles in `stack` (load order). Items are taken in order: an
    /// `@define` value is replaced when it is defined (1,024-byte buffer) and replaces a define of the same name;
    /// an `@import` is read through `source` and loaded after `stack` and this sheet so far; a declaration value is
    /// replaced with this sheet's defines so far and its imports, then each style of `stack`, latest first (4,096
    /// bytes). Each style is one pass that does not read inserted text again ([`substitute`]).
    ///
    /// Fails as the engine fails the whole file: a replacement that does not fit ([`StyleError::Replace`]), or an
    /// import of this style itself, of a style already on the stack, or of one `source` does not have or that does
    /// not load ([`StyleError::Import`]).
    pub fn load(&self, path: &str, stack: &[Loaded], source: &dyn Fn(&str) -> Option<String>) -> Result<Loaded, StyleError> {
        let mut budget = MAX_LOADS;
        self.load_in(path, stack, Some(source), &mut budget, 0)
    }

    fn load_in(&self, path: &str, stack: &[Loaded], source: Option<&Source<'_>>, budget: &mut usize, depth: usize) -> Result<Loaded, StyleError> {
        let mut me = Loaded { path: path.to_owned(), ..Loaded::default() };
        let named = crate::link::NamedPaths::game();
        for item in &self.items {
            match item.kind {
                ItemKind::Define => {
                    let Some(v) = &item.value else { continue };
                    let value = replace(&stored(self.get(v)), DEFINE_CAP, &me, stack).map_err(|_| StyleError::Replace { at: v.start })?;
                    let name = self.get(&item.head);
                    match me.defines.iter_mut().find(|(k, _)| k == name) {
                        Some(d) => d.1 = value,
                        None => me.defines.push((name.to_owned(), value)),
                    }
                }
                ItemKind::Import => {
                    let Some(source) = source else { continue };
                    let url = urls_in(self.text, item.head.clone()).first().map(|u| stored(self.get(u))).unwrap_or_default();
                    let target = crate::link::resolve(&url, &named).map(|p| p.to_ascii_lowercase()).unwrap_or(url);
                    let fail = |reason: &str| StyleError::Import { path: target.clone(), reason: reason.to_owned() };
                    if target.eq_ignore_ascii_case(path) {
                        return Err(fail("a style cannot import itself"));
                    }
                    if stack.iter().any(|s| s.path.eq_ignore_ascii_case(&target)) {
                        return Err(fail("already loaded for the panel, from the layout or another @import"));
                    }
                    if depth >= MAX_IMPORT_DEPTH || *budget == 0 {
                        return Err(fail("too many imports"));
                    }
                    *budget -= 1;
                    let text = source(&target).ok_or_else(|| fail("no such style"))?;
                    let sheet = Sheet::scan(&text).map_err(|e| fail(&e.to_string()))?;
                    let mut inner: Vec<Loaded> = stack.iter().map(Loaded::defines_only).collect();
                    inner.push(me.defines_only());
                    let loaded = sheet.load_in(&target, &inner, Some(source), budget, depth + 1).map_err(|e| match e {
                        e @ StyleError::Import { .. } => e,
                        e => fail(&e.to_string()),
                    })?;
                    me.imports.push(loaded);
                }
                _ => {
                    for d in item.blocks.iter().flat_map(|b| &b.declarations) {
                        let value = replace(&stored(self.get(&d.value)), VALUE_CAP, &me, stack).map_err(|_| StyleError::Replace { at: d.value.start })?;
                        me.values.push(value);
                    }
                }
            }
        }
        Ok(me)
    }

    /// The declarations the engine drops ([`check_value`], partial), with why. With a `scope` the values are
    /// replaced as [`Sheet::load`] does there. Without one only this sheet's own defines are replaced and imports
    /// are not read; a refused value that still holds a word ([`words`]) is then [`Dropped::Outside`], since a
    /// style loaded before this one for the panel may define it.
    pub fn invalid_values(&self, scope: Option<&Scope<'_>>) -> Result<Vec<(&Declaration, Dropped)>, StyleError> {
        let mut budget = MAX_LOADS;
        let loaded = match scope {
            Some(s) => self.load_in(s.path, s.stack, Some(s.source), &mut budget, 0)?,
            None => self.load_in("", &[], None, &mut budget, 0)?,
        };
        let mut out = Vec::new();
        for ((_, _, d), value) in self.declarations().zip(&loaded.values) {
            if let Check::Invalid(why) = check_value(self.get(&d.name), value) {
                let outside = if scope.is_none() { words(value).next() } else { None };
                out.push((d, outside.map_or(Dropped::Invalid(why), |w| Dropped::Outside(w.to_owned()))));
            }
        }
        Ok(out)
    }
}

/// Loads a panel's styles in order, each after the ones before it, as the engine loads a layout's `STYLES`
/// includes: the stack for the next style, and the scope ([`Scope`]) of each. `source` gives a style's body text
/// by resource path; a style it does not have, or that does not load, is an error.
pub fn load_styles(paths: &[&str], source: &dyn Fn(&str) -> Option<String>) -> Result<Vec<Loaded>, StyleError> {
    let mut out: Vec<Loaded> = Vec::new();
    for path in paths {
        let fail = |reason: String| StyleError::Import { path: (*path).to_owned(), reason };
        let text = source(path).ok_or_else(|| fail("no such style".to_owned()))?;
        let sheet = Sheet::scan(&text).map_err(|e| fail(e.to_string()))?;
        let loaded = sheet.load(path, &out, source).map_err(|e| match e {
            e @ StyleError::Import { .. } => e,
            e => fail(e.to_string()),
        })?;
        out.push(loaded);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSS: &str = "@define c: #fff;@import url(\"s2r://p/base.vcss\");.a,.b c{width: 10px;background-image: url(\"s2r://p/a_png.vtex\");}@keyframes 'pulse'{0%{opacity: 1;}100%{opacity: 0.5;}}.d{wash-color: rgb(1, 2, 3);}";

    #[test]
    fn the_parts_of_a_sheet() {
        let s = Sheet::scan(CSS).unwrap();
        let kinds: Vec<_> = s.items().iter().map(|i| i.kind).collect();
        assert_eq!(kinds, [ItemKind::Define, ItemKind::Import, ItemKind::Rule, ItemKind::Keyframes, ItemKind::Rule]);
        assert_eq!((s.get(&s.items()[0].head), s.get(s.items()[0].value.as_ref().unwrap())), ("c", "#fff"));
        assert_eq!(s.get(&s.items()[2].head), ".a,.b c");
        assert_eq!(s.get(&s.items()[3].head), "'pulse'");
        let decls: Vec<_> = s.declarations().map(|(_, _, d)| (s.get(&d.name), s.get(&d.value))).collect();
        assert_eq!(
            decls,
            [("width", "10px"), ("background-image", "url(\"s2r://p/a_png.vtex\")"), ("opacity", "1"), ("opacity", "0.5"), ("wash-color", "rgb(1, 2, 3)")]
        );
        let urls: Vec<_> = s.urls().iter().map(|u| (s.get(&u.span), u.item, u.property.as_ref().map(|p| s.get(p)))).collect();
        assert_eq!(urls, [("s2r://p/base.vcss", 1, None), ("s2r://p/a_png.vtex", 2, Some("background-image"))]);
        assert_eq!(s.write(), CSS);
        assert_eq!(s.get(&s.find(".d", "WASH-COLOR").unwrap().value), "rgb(1, 2, 3)");
    }

    #[test]
    fn trivia_and_quotes_are_kept() {
        let css = " /* x */ .a { width : 1px ; // line\n height: 2px; }\n@define m: \"file://{resources}/v.webm\";\t";
        let s = Sheet::scan(css).unwrap();
        assert_eq!(s.write(), css);
        let decls: Vec<_> = s.declarations().map(|(_, _, d)| (s.get(&d.name), s.get(&d.value))).collect();
        assert_eq!(decls, [("width", "1px"), ("height", "2px")]);
        assert_eq!(s.get(s.items()[1].value.as_ref().unwrap()), "\"file://{resources}/v.webm\"");
    }

    #[test]
    fn what_the_engine_drops_is_refused() {
        for (css, want) in [
            ("@media x{.a{b: c;}}", "at-rule"),
            (".a;", "selector"),
            (".a{b c;}", "declaration"),
            (".a{b: c;", "unclosed"),
            ("}", "unexpected"),
            (".a{b: \"c;}", "quote"),
            ("@define x;", "declaration"),
            (".a{b: c}", "semicolon"),
            (".a{b c: d;}", "declaration"),
            (".a{b: ;}", "empty"),
        ] {
            let e = Sheet::scan(css).unwrap_err();
            let got = match e {
                StyleError::UnknownAtRule { .. } => "at-rule",
                StyleError::Selector { .. } => "selector",
                StyleError::Declaration { .. } => "declaration",
                StyleError::Unclosed { .. } => "unclosed",
                StyleError::Unexpected { .. } => "unexpected",
                StyleError::Quote { .. } => "quote",
                StyleError::MissingSemicolon { .. } => "semicolon",
                StyleError::EmptyValue { .. } => "empty",
                _ => "other",
            };
            assert_eq!(got, want, "{css}");
        }
        let long = format!("{}{{a: b;}}", "x".repeat(3000));
        assert!(matches!(Sheet::scan(&long), Err(StyleError::TokenTooLong { .. })));
    }

    #[test]
    fn span_edits_keep_every_other_byte() {
        let s = Sheet::scan(CSS).unwrap();
        let width = s.find(".a,.b c", "width").unwrap().value.clone();
        let url = s.urls()[1].span.clone();
        let out = s.replace(&[(url.clone(), "s2r://p/b.vsvg"), (width.clone(), "fill-parent-flow( 1 )")]).unwrap();
        assert_eq!(out, CSS.replace("10px", "fill-parent-flow( 1 )").replace("p/a_png.vtex", "p/b.vsvg"));
        assert!(matches!(s.replace(&[(0..3, "x")]), Err(StyleError::NotASpan(_))));
        assert!(matches!(s.replace(&[(width.clone(), "1px"), (width.clone(), "2px")]), Err(StyleError::Overlap(_))));
        // A value that breaks the sheet is refused.
        assert!(s.replace(&[(width, "1px}x")]).is_err());
    }

    #[test]
    fn what_the_tokenizer_fails_is_refused() {
        let v = |n| format!(".a{{b: {};}}", "x".repeat(n));
        let d = |n| format!("@define a: {};", "x".repeat(n));
        for ok in [
            ".a{b: c\\\\d;}".to_owned(),
            ".a{b: \"x\\\"y\";}".to_owned(),
            ".a{b: 'x\\\"y';}".to_owned(),
            v(4095),
            d(1023),
            "@define a-B_9: x;".to_owned(),
            "@define a : x;".to_owned(),
            "@keyframes 'p q'{FROM{b: c;}-5.5%{b: c;}50%,x{b: c;}to{b: c;}}".to_owned(),
            ".a{\"b c\": d;}".to_owned(),
            ".a{b:/* x */c;}".to_owned(),
        ] {
            assert!(Sheet::scan(&ok).is_ok(), "{ok}");
        }
        for (bad, want) in [
            (".a{b: c\\d;}".to_owned(), "escape"),
            (".a{b: \"x\\y\";}".to_owned(), "escape"),
            (".a{background-image: url(\"file://{images}\\hero.png\");}".to_owned(), "escape"),
            (".a{b: \\\"x\\\";}".to_owned(), "escape"),
            (".a\\b{b: c;}".to_owned(), "escape"),
            (v(4096), "long"),
            (v(5000), "long"),
            (d(1024), "long"),
            (d(2000), "long"),
            ("@define a.b: x;".to_owned(), "name"),
            ("@define : x;".to_owned(), "name"),
            ("@define a b: x;".to_owned(), "declaration"),
            ("@define a: ;".to_owned(), "empty"),
            ("@keyframes pulse{0%{b: c;}}".to_owned(), "keyframes"),
            ("@keyframes \"pulse\"{0%{b: c;}}".to_owned(), "keyframes"),
            ("@keyframes ''{0%{b: c;}}".to_owned(), "keyframes"),
            ("@keyframes 'p'{50{b: c;}}".to_owned(), "frame"),
            ("@keyframes 'p'{%{b: c;}}".to_owned(), "frame"),
            ("@keyframes 'p'{1.2.3%{b: c;}}".to_owned(), "frame"),
            ("@keyframes 'p'{0% 50%{b: c;}}".to_owned(), "selector"),
            ("@import url( \"s2r://a.vcss\" );".to_owned(), "import"),
            ("@import \"s2r://a.vcss\";".to_owned(), "import"),
            (".a{: b;}".to_owned(), "declaration"),
            (".a{b: c;}\0".to_owned(), "unexpected"),
        ] {
            let got = match Sheet::scan(&bad) {
                Err(StyleError::Escape { .. }) => "escape",
                Err(StyleError::TokenTooLong { .. }) => "long",
                Err(StyleError::DefineName { .. }) => "name",
                Err(StyleError::Declaration { .. }) => "declaration",
                Err(StyleError::EmptyValue { .. }) => "empty",
                Err(StyleError::KeyframesName { .. }) => "keyframes",
                Err(StyleError::Frame { .. }) => "frame",
                Err(StyleError::Selector { .. }) => "selector",
                Err(StyleError::ImportUrl { .. }) => "import",
                Err(StyleError::Unexpected { .. }) => "unexpected",
                other => panic!("{bad:?}: {other:?}"),
            };
            assert_eq!(got, want, "{bad:?}");
        }
        // An edit is refused the same way.
        let s = Sheet::scan(".a{b: c;}").unwrap();
        let value = s.find(".a", "b").unwrap().value.clone();
        assert!(matches!(s.replace(&[(value.clone(), "c\\d")]), Err(StyleError::Escape { .. })));
        assert!(matches!(s.replace(&[(value, &"x".repeat(4096))]), Err(StyleError::TokenTooLong { .. })));
    }

    fn source(files: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let files: Vec<(String, String)> = files.iter().map(|(p, t)| ((*p).to_owned(), (*t).to_owned())).collect();
        move |p: &str| files.iter().find(|(k, _)| k == p).map(|(_, t)| t.clone())
    }

    fn no_source(_: &str) -> Option<String> {
        None
    }

    fn dropped<'a>(s: &'a Sheet<'_>, scope: Option<&Scope<'_>>) -> Vec<(&'a str, Dropped)> {
        s.invalid_values(scope).unwrap().into_iter().map(|(d, why)| (s.get(&d.value), why)).collect()
    }

    #[test]
    fn defines_come_from_the_styles_loaded_before() {
        let src =
            source(&[("p/base.vcss", "@define offWhite: #eee;@define c: red;"), ("p/later.vcss", "@define c: bleu;"), ("p/imp.vcss", "@define sizeM: 10px;")]);
        let stack = load_styles(&["p/base.vcss", "p/later.vcss"], &src).unwrap();
        assert_eq!(stack[0].defines, [("offWhite".to_owned(), "#eee".to_owned()), ("c".to_owned(), "red".to_owned())]);
        let css = "@import url(\"s2r://p/imp.vcss\");.a{color: offWhite;width: sizeM;}.b{color: c;}.d{color: own;}@define own: #fff;";
        let s = Sheet::scan(css).unwrap();
        // Without a scope a refused value may hold a define from elsewhere.
        assert_eq!(
            dropped(&s, None),
            [
                ("offWhite", Dropped::Outside("offWhite".to_owned())),
                ("sizeM", Dropped::Outside("sizeM".to_owned())),
                ("c", Dropped::Outside("c".to_owned())),
                ("own", Dropped::Outside("own".to_owned()))
            ]
        );
        // With one: the latest style wins, and a define after its use does not count.
        let scope = Scope { path: "p/x.vcss", stack: &stack, source: &src };
        assert_eq!(dropped(&s, Some(&scope)), [("c", Dropped::Invalid("not a colour")), ("own", Dropped::Invalid("not a colour"))]);
        let loaded = s.load("p/x.vcss", &stack, &src).unwrap();
        assert_eq!(loaded.values, ["#eee", "10px", "bleu", "own"]);
        assert_eq!(loaded.imports[0].path, "p/imp.vcss");
        // A define's value is replaced when it is defined.
        let s = Sheet::scan("@define x: c c;.a{color: x;}").unwrap();
        let l = s.load("p/y.vcss", &stack, &src).unwrap();
        assert_eq!((l.defines[0].1.as_str(), l.values[0].as_str()), ("bleu bleu", "bleu bleu"));
    }

    #[test]
    fn imports_the_engine_refuses_fail_the_load() {
        let src = source(&[("p/a.vcss", "@import url(\"s2r://p/b.vcss\");"), ("p/b.vcss", "@import url(\"s2r://p/a.vcss\");"), ("p/bad.vcss", ".a{")]);
        let load = |css: &str, stack: &[Loaded]| Sheet::scan(css).unwrap().load("p/x.vcss", stack, &src);
        assert!(matches!(load("@import url(\"s2r://p/none.vcss\");", &[]), Err(StyleError::Import { .. })));
        assert!(matches!(load("@import url(\"s2r://p/x.vcss\");", &[]), Err(StyleError::Import { .. })));
        assert!(matches!(load("@import url(\"s2r://p/bad.vcss\");", &[]), Err(StyleError::Import { .. })));
        // A cycle meets a style already on the stack.
        assert!(matches!(load("@import url(\"s2r://p/a.vcss\");", &[]), Err(StyleError::Import { .. })));
        let stack = load_styles(&["p/b.vcss"], &source(&[("p/b.vcss", ".b{c: d;}")])).unwrap();
        assert!(matches!(load("@import url(\"s2r://p/b.vcss\");", &stack), Err(StyleError::Import { .. })));
        assert!(load_styles(&["p/none.vcss"], &src).is_err());
    }

    #[test]
    fn define_replacement_is_bounded() {
        // A define that names itself 20 times, used once: one pass, no growth.
        let words = vec!["a"; 20].join(" ");
        let css = format!("@define a: {words};.x{{width: a;}}");
        let l = Sheet::scan(&css).unwrap().load("p/x.vcss", &[], &no_source).unwrap();
        assert_eq!(l.values, std::slice::from_ref(&words));
        // Through a stack each style is a new pass; the buffer stops it as the engine does.
        let files: Vec<(String, String)> = (0..8).map(|i| (format!("p/{i}.vcss"), format!("@define a: {words};"))).collect();
        let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
        let src = source(&refs);
        let paths: Vec<&str> = refs.iter().map(|(p, _)| *p).collect();
        assert!(matches!(load_styles(&paths, &src), Err(StyleError::Import { .. })));
        let stack = load_styles(&paths[..2], &src).unwrap();
        let s = Sheet::scan(".x{width: a;}").unwrap();
        assert!(matches!(s.load("p/x.vcss", &stack, &no_source), Err(StyleError::Replace { .. })));
        let big = format!("@define a: {};.x{{width: a a a a a;}}", "x".repeat(1000));
        assert!(matches!(Sheet::scan(&big).unwrap().load("p/x.vcss", &[], &no_source), Err(StyleError::Replace { .. })));
    }

    #[test]
    fn odd_text_never_panics() {
        for t in ["", "@", "@define", "/*", "//", "a{", "a{b:", "a{b:\\", "'", "@keyframes x{", "@keyframes x{0%", "a{b:c}}", "\u{e9}{\u{e9}:\u{e9}}"] {
            if let Ok(s) = Sheet::scan(t) {
                assert_eq!(s.write(), t);
                let _ = s.urls();
            }
        }
    }
}

impl crate::File<'_> {
    /// The style body scanned; a body that is not UTF-8 is refused.
    pub fn style(&self) -> crate::Result<Sheet<'_>> {
        if self.kind() != crate::Kind::Style {
            return Err(crate::Error::NoReferences(self.kind()));
        }
        Ok(Sheet::scan(self.data.text()?)?)
    }

    /// Replaces spans of the style body ([`Sheet::replace`]) and brings the image table and `RERL` in step with
    /// the images the new body names ([`crate::File::sync_images`]). On an error nothing changes.
    pub fn edit_style(&mut self, edits: &[(Range<usize>, &str)], lookup: impl FnMut(&str) -> Option<crate::ImageInfo>) -> crate::Result<crate::Synced> {
        let before = self.named_images()?;
        let text = self.style()?.replace(edits)?;
        let saved = self.data.clone();
        self.data.set_body(text);
        self.sync_images(&before, lookup).inspect_err(|_| self.data = saved)
    }

    /// Points a `url(...)` of the style (its text span, from [`Sheet::urls`]) at another file: a source form
    /// (`file://{images}/x.png`, `a/x.svg`) is resolved through `named` as the engine resolves it and written as
    /// the compiler writes it, `s2r://` and the compiled path. The table and `RERL` follow.
    ///
    /// The target must fit the slot: an `@import` takes a style (`.vcss`); a declaration or define value takes an
    /// image (`.vtex`, `.vsvg`, at most 259 bytes), as every game style has it. An `@import` of a style the game
    /// does not have fails the whole stylesheet in the engine; [`Sheet::load`] checks that against a source.
    pub fn set_style_url(
        &mut self,
        url: &Range<usize>,
        target: &str,
        named: &crate::link::NamedPaths,
        lookup: impl FnMut(&str) -> Option<crate::ImageInfo>,
    ) -> crate::Result<crate::Synced> {
        let bad = |reason: String| StyleError::Target { target: target.to_owned(), reason };
        let sheet = self.style()?;
        let u = sheet.urls().into_iter().find(|u| u.span == *url).ok_or_else(|| StyleError::NotASpan(url.clone()))?;
        let import = sheet.items().get(u.item).is_some_and(|i| i.kind == ItemKind::Import);
        let path = crate::link::resolve(target, named).map_err(|e| bad(e.to_string()))?;
        let fits = if import { path.to_ascii_lowercase().ends_with(".vcss") } else { crate::table::is_image(&path) };
        if !fits {
            return Err(bad(if import { "an @import takes a style (.vcss)" } else { "a property takes an image (.vtex, .vsvg)" }.to_owned()).into());
        }
        if !import && path.len() > crate::MAX_PATH {
            return Err(bad("longer than a table path (259 bytes)".to_owned()).into());
        }
        let text = format!("s2r://{path}");
        self.edit_style(&[(url.clone(), text.as_str())], lookup)
    }
}

#[cfg(test)]
mod file_tests {
    use super::StyleError;
    use crate::file::tests::style;
    use crate::link::NamedPaths;
    use crate::{File, ImageInfo, Kind};

    #[test]
    fn a_style_url_edit_is_whole() {
        let body = ".a{background-image: url(\"s2r://p/a_png.vtex\");width: 10px;}";
        let bytes = style(body, &[("p/a_png.vtex", 8, 8)], true);
        let mut f = File::parse(&bytes, Kind::Style).unwrap();
        let url = f.style().unwrap().urls()[0].span.clone();
        let g = NamedPaths::game();
        assert!(f.set_style_url(&url, "panel://x", &g, |_| None).is_err());
        assert_eq!(f.to_bytes().unwrap(), bytes);
        let s = f.set_style_url(&url, "file://{images}/b.png", &g, |_| Some(ImageInfo { width: 2, height: 3, source_crc: 4 })).unwrap();
        assert_eq!(s.added, ["panorama/images/b_png.vtex"]);
        assert_eq!(f.data().text().unwrap(), body.replace("p/a_png.vtex", "panorama/images/b_png.vtex"));
        assert_eq!(f.rerl().unwrap()[0].name, "panorama/images/b_png.vtex");
        let width = f.style().unwrap().find(".a", "width").unwrap().value.clone();
        f.edit_style(&[(width.clone(), "fit-children")], |_| None).unwrap();
        assert!(f.data().text().unwrap().ends_with("width: fit-children;}"));
        // A broken value is refused and changes nothing.
        let before = f.to_bytes().unwrap();
        let width = f.style().unwrap().find(".a", "width").unwrap().value.clone();
        assert!(matches!(f.edit_style(&[(width, "1px}")], |_| None), Err(crate::Error::Style(crate::style::StyleError::MissingSemicolon { .. }))));
        assert_eq!(f.to_bytes().unwrap(), before);
    }

    #[test]
    fn a_style_url_must_fit_its_slot() {
        let body = "@import url(\"s2r://panorama/styles/base.vcss\");.a{background-image: url(\"s2r://p/a_png.vtex\");}";
        let bytes = style(body, &[("p/a_png.vtex", 8, 8)], true);
        let mut f = File::parse(&bytes, Kind::Style).unwrap();
        let urls: Vec<_> = f.style().unwrap().urls().iter().map(|u| u.span.clone()).collect();
        let g = NamedPaths::game();
        let info = |_: &str| Some(ImageInfo { width: 1, height: 1, source_crc: 1 });
        let long = format!("file://{{images}}/{}.png", "x".repeat(300));
        for (u, bad) in [
            (&urls[1], "file://{resources}/styles/x.css"),
            (&urls[1], "s2r://panorama/layout/x.vxml"),
            (&urls[1], long.as_str()),
            (&urls[0], "file://{images}/x.png"),
            (&urls[0], "s2r://panorama/images/x.vsvg"),
        ] {
            assert!(matches!(f.set_style_url(u, bad, &g, info), Err(crate::Error::Style(StyleError::Target { .. }))), "{bad}");
        }
        assert_eq!(f.to_bytes().unwrap(), bytes);
        assert!(matches!(f.set_style_url(&(0..1), "file://{images}/x.png", &g, info), Err(crate::Error::Style(StyleError::NotASpan(_)))));
        f.set_style_url(&urls[0], "file://{resources}/styles/other.css", &g, info).unwrap();
        assert!(f.data().text().unwrap().starts_with("@import url(\"s2r://panorama/styles/other.vcss\");"));
        let image = f.style().unwrap().urls()[1].span.clone();
        f.set_style_url(&image, "s2r://panorama/images/y.svg", &g, info).unwrap();
        assert_eq!(f.data().images()[0].path, "panorama/images/y.vsvg");
    }
}
