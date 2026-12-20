//! The text of a compiled style: a lossless scan into rules, at-rules, declarations and `url(...)` references,
//! and span edits that keep every other byte.
//!
//! The scan follows `CStyleFile::BLoadFromBuffer` (`sub_180162FC0`): whitespace and comments (`/* */`, `//` to the
//! end of the line) are skipped between tokens; a token runs to `;`, `{` or `}` outside quotes (`"` or `'`, `\`
//! escapes); a top-level token is `@define`, `@keyframes`, `@import` or a rule's selector. Any other at-rule, a
//! selector with no block, or text left at the end fails the whole stylesheet in the engine, and the scan refuses
//! the same. Inside a block (`sub_1801671F0`) each declaration is `name: value;`: a name with a space in it
//! (`Missing colon`), an empty value (`Failed to parse property value`) or a missing `;`, the last one in a block
//! too (`Missing semicolon`), fails the stylesheet. The game's styles are minified
//! (no comments, no line breaks), but the scan keeps whatever trivia it finds.
//!
//! Value checks live in [`check_value`]: partial, for the value kinds traced in `panorama.dll`. A value the
//! property's parser refuses only drops that declaration (`Invalid value for property`), not the stylesheet.

use std::ops::Range;

mod check;
pub use check::{check_value, substitute, Check, COLOR_NAMES};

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
    /// The engine reads a top-level token into 2,048 bytes.
    #[error("at {at}: a token of {len} bytes, the engine reads at most 2047")]
    TokenTooLong { at: usize, len: usize },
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
    /// `@keyframes name{ frame{declarations} ... }`
    Keyframes,
}

/// One `name: value` of a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    /// From the name to the end, `;` included when there is one.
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
    /// A rule's selector, a define's or keyframes' name, an import's prelude.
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

const MAX_TOKEN: usize = 2047;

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

    // Up to the first stop byte outside quotes; returns where it stopped (the stop is not taken).
    fn until(&mut self, stops: &[u8]) -> Result<usize, StyleError> {
        let mut quote: Option<(u8, usize)> = None;
        let mut escaped = false;
        while let Some(c) = self.peek() {
            if escaped {
                escaped = false;
            } else if c == b'\\' {
                escaped = true;
            } else if let Some((q, _)) = quote {
                if c == q {
                    quote = None;
                }
            } else if c == b'"' || c == b'\'' {
                quote = Some((c, self.at));
            } else if stops.contains(&c) {
                return Ok(self.at);
            }
            self.at += 1;
        }
        match quote {
            Some((_, at)) => Err(StyleError::Quote { at }),
            None => Ok(self.at),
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

impl<'a> Sheet<'a> {
    /// Scans a style body; refuses what the engine refuses at the token level.
    pub fn scan(text: &'a str) -> Result<Self, StyleError> {
        let b = text.as_bytes();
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
                    let end = c.until(b";{}")?;
                    check_token(start, end)?;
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
        let name_end = b[start..].iter().position(|&x| matches!(x, b' ' | b';' | b'{' | b'}') || is_space(x)).map_or(b.len(), |n| start + n);
        let name = &b[start..name_end];
        c.at = name_end;
        let lower = name.to_ascii_lowercase();
        let kind = match lower.as_slice() {
            b"@define" => ItemKind::Define,
            b"@import" => ItemKind::Import,
            b"@keyframes" => ItemKind::Keyframes,
            _ => return Err(StyleError::UnknownAtRule { at: start, name: String::from_utf8_lossy(name).into_owned() }),
        };
        c.trivia();
        let head_start = c.at;
        if kind == ItemKind::Keyframes {
            let end = c.until(b";{}")?;
            if c.peek() != Some(b'{') {
                return Err(StyleError::Selector { at: head_start });
            }
            let head = trim(b, head_start..end);
            c.at += 1;
            let mut frames = Vec::new();
            loop {
                c.trivia();
                match c.peek() {
                    None => return Err(StyleError::Unclosed { at: start }),
                    Some(b'}') => {
                        c.at += 1;
                        return Ok(Item { kind, span: start..c.at, head, value: None, blocks: frames });
                    }
                    Some(x @ (b';' | b'{')) => return Err(StyleError::Unexpected { at: c.at, found: char::from(x) }),
                    Some(_) => {
                        let s = c.at;
                        let e = c.until(b";{}")?;
                        if c.peek() != Some(b'{') {
                            return Err(StyleError::Selector { at: s });
                        }
                        frames.push(Self::block(c, trim(b, s..e))?);
                    }
                }
            }
        }
        let end = c.until(b";{}")?;
        if c.peek() != Some(b';') {
            return Err(StyleError::Unexpected { at: end, found: c.peek().map_or('\0', char::from) });
        }
        c.at += 1;
        let prelude = trim(b, head_start..end);
        let (head, value) = if kind == ItemKind::Define {
            let colon = b[prelude.clone()].iter().position(|&x| x == b':').map(|n| prelude.start + n).ok_or(StyleError::Declaration { at: head_start })?;
            (trim(b, prelude.start..colon), Some(trim(b, colon + 1..prelude.end)))
        } else {
            (prelude, None)
        };
        Ok(Item { kind, span: start..c.at, head, value, blocks: Vec::new() })
    }

    // At `{`: the declarations up to the matching `}`.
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
                Some(b';') => return Err(StyleError::Declaration { at: start }),
                Some(_) => {
                    let name_end = c.until(b":;{}")?;
                    if c.peek() != Some(b':') {
                        return Err(StyleError::Declaration { at: start });
                    }
                    c.at += 1;
                    let value_start = c.at;
                    let value_end = c.until(b";{}")?;
                    let (name, value) = (trim(b, start..name_end), trim(b, value_start..value_end));
                    if b[name.clone()].iter().any(|&x| is_space(x)) {
                        return Err(StyleError::Declaration { at: start });
                    }
                    if value.is_empty() {
                        return Err(StyleError::EmptyValue { at: value_start });
                    }
                    match c.peek() {
                        Some(b';') => c.at += 1,
                        Some(b'}') => return Err(StyleError::MissingSemicolon { at: c.at }),
                        Some(x) => return Err(StyleError::Unexpected { at: c.at, found: char::from(x) }),
                        None => return Err(StyleError::Unclosed { at: open }),
                    }
                    declarations.push(Declaration { span: start..c.at, name, value });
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

    /// The `@define`s of this sheet, name and value, in order.
    pub fn defines(&self) -> Vec<(&'a str, &'a str)> {
        self.items.iter().filter(|i| i.kind == ItemKind::Define).filter_map(|i| Some((self.get(&i.head), self.get(i.value.as_ref()?)))).collect()
    }

    /// The declarations whose value the engine's parser refuses ([`check_value`], partial): the engine drops each
    /// with a warning and keeps the rest. Values are checked with this sheet's defines and `imported` (the defines of
    /// the styles it imports) substituted; a later define wins. A name no define gives is checked as written.
    pub fn invalid_values(&self, imported: &[(&str, &str)]) -> Vec<(&Declaration, &'static str)> {
        let mut all: Vec<(&str, &str)> = imported.to_vec();
        all.extend(self.defines());
        let lookup = |n: &str| all.iter().rev().find(|(k, _)| *k == n).map(|(_, v)| *v);
        self.declarations()
            .filter_map(|(_, _, d)| match check_value(self.get(&d.name), &substitute(self.get(&d.value), lookup)) {
                Check::Invalid(why) => Some((d, why)),
                _ => None,
            })
            .collect()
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

fn check_token(start: usize, end: usize) -> Result<(), StyleError> {
    if end - start > MAX_TOKEN {
        return Err(StyleError::TokenTooLong { at: start, len: end - start });
    }
    Ok(())
}

// The text spans of `url(...)` inside a range: inside the quotes, or trimmed when unquoted.
fn urls_in(text: &str, range: Range<usize>) -> Vec<Range<usize>> {
    let Some(part) = text.get(range.clone()) else { return Vec::new() };
    crate::link::style_urls(part).into_iter().map(|u| u.span.start + range.start..u.span.end + range.start).collect()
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
    pub fn set_style_url(
        &mut self,
        url: &Range<usize>,
        target: &str,
        named: &crate::link::NamedPaths,
        lookup: impl FnMut(&str) -> Option<crate::ImageInfo>,
    ) -> crate::Result<crate::Synced> {
        let path = crate::link::resolve(target, named).map_err(|e| StyleError::Target { target: target.to_owned(), reason: e.to_string() })?;
        let text = format!("s2r://{path}");
        self.edit_style(&[(url.clone(), text.as_str())], lookup)
    }
}

#[cfg(test)]
mod file_tests {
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
}
