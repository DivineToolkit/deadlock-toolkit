//! The localizer's reader: which pairs it reads, what it stores, where it stops.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use s2_kv1::{condition_holds, Symbols};

use crate::error::{Error, Reject};
use crate::lang::Lang;
use crate::scan::{Braces, Text, Tok, KEY_ROOM, VALUE_ROOM};
use crate::{variant, Encoding};

/// Largest file accepted by default, in bytes.
pub const MAX_LEN: usize = 64 << 20;

/// How the game loads the file.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Options {
    /// The language the file is loaded as (`english`, `german`, ...). The game loads the English file first, then
    /// the one of its language over it.
    pub language: String,
    /// What `[$X]` conditions mean.
    pub symbols: Symbols,
    /// `DuplicateTokensFail` in the `Localize` block of `gameinfo.gi`: a second, different value is refused.
    pub duplicate_tokens_fail: bool,
    pub max_len: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options { language: "english".into(), symbols: Symbols::default(), duplicate_tokens_fail: false, max_len: MAX_LEN }
    }
}

impl Options {
    #[must_use]
    pub fn with_language(mut self, language: &str) -> Self {
        language.clone_into(&mut self.language);
        self
    }

    #[must_use]
    pub fn with_symbols(mut self, symbols: Symbols) -> Self {
        self.symbols = symbols;
        self
    }

    #[must_use]
    pub fn with_duplicate_tokens_fail(mut self, fail: bool) -> Self {
        self.duplicate_tokens_fail = fail;
        self
    }

    #[must_use]
    pub fn with_max_len(mut self, max_len: usize) -> Self {
        self.max_len = max_len;
        self
    }
}

/// The letters after a token name's last `:`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Flags {
    pub f: bool,
    /// Has a gender: the stored name drops the suffix.
    pub n: bool,
    /// Has plurals: the stored name drops the suffix.
    pub l: bool,
}

/// What became of a pair of the token block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fate {
    /// The first pair of its name.
    Stored,
    /// Replaced the value pair `earlier` had set.
    Overwrote {
        earlier: usize,
    },
    /// Same name and value as the value held: nothing changes.
    Same,
    Dropped(Drop),
}

/// Why a pair was not stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Drop {
    /// Its `[$X]` condition is false.
    Condition,
    /// An `[english]` name in a file of another language.
    EnglishOnly,
    /// The name starts with `#`.
    Hash,
    /// `:l` without `:n`.
    PluralWithoutGender,
    /// A different value for a name already held, with `DuplicateTokensFail` on.
    Duplicate,
}

/// Where reading ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stop {
    /// At a `}` key, the usual end.
    Closed { line: usize },
    /// At the end of the text or a NUL byte.
    End,
    /// At an unquoted word, an empty key or a misplaced brace: the rest of the file is ignored.
    Bare { line: usize },
    /// The game dies at this pair.
    Fatal { line: usize },
}

/// A token name that ends the game (`Plat_FatalError`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fatal {
    /// A suffix letter other than `f g l n p`, in any language.
    UsageChar(char),
    /// `:g` in the English file.
    G,
    /// `:p` in the English file.
    P,
    /// A `{context}` in the English file.
    Context,
}

/// What the localizer logs as `LOCFAIL`; the file then reports failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Locfail {
    Hash,
    PluralWithoutGender,
    Duplicate,
    /// A `:n` value without `#|..|#` variants, in a language that has genders.
    NoGender,
    /// A variant of a `:n` value without a gender the reader knows (`m f n c mp ma mi`).
    VariantNoGender,
    /// A gender the language does not have.
    BadGender,
    /// Gender variants on a token without `:n`.
    VariantsWithoutGender,
    MixedGenders,
    /// A plural count on a token without `:l`.
    PluralWithoutL,
    /// Several variants in the English file.
    Parts,
    /// `:f` with `:n` or `:l`.
    FWithOthers,
    /// Variants in the English file on a token with no suffix letter.
    NoFlags,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Issue {
    /// A key past 127 bytes, cut.
    KeyCut,
    /// A value past 24575 bytes, cut.
    ValueCut,
    /// A condition past 199 bytes, cut.
    ConditionCut,
    Locfail(Locfail),
    Fatal(Fatal),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: usize,
    pub issue: Issue,
}

/// A pair of the token block, as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    key: Vec<u8>,
    name: Vec<u8>,
    flags: Flags,
    value: Vec<u8>,
    condition: Option<String>,
    fate: Fate,
    line: usize,
    pub(crate) value_span: Option<Range<usize>>,
}

impl Pair {
    /// The key as written, escapes applied.
    pub fn key(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.key)
    }

    pub fn key_bytes(&self) -> &[u8] {
        &self.key
    }

    /// The name the token is stored and looked up by: `hero_x` for `hero_x:n`.
    pub fn name(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.name)
    }

    pub fn name_bytes(&self) -> &[u8] {
        &self.name
    }

    pub fn flags(&self) -> Flags {
        self.flags
    }

    /// The value, escapes applied.
    pub fn value(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.value)
    }

    pub fn value_bytes(&self) -> &[u8] {
        &self.value
    }

    /// The condition after the value, as written: `[$WIN32]`.
    pub fn condition(&self) -> Option<&str> {
        self.condition.as_deref()
    }

    pub fn fate(&self) -> Fate {
        self.fate
    }

    /// The line of the key, from 1.
    pub fn line(&self) -> usize {
        self.line
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    /// The pair that named it first, whose value pair holds the value, whose value decides.
    named: usize,
    value: usize,
    winner: usize,
}

/// A parsed file: its bytes, its pairs and the tokens the engine holds from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocFile {
    pub(crate) bytes: Vec<u8>,
    pub(crate) encoding: Encoding,
    pub(crate) options: Options,
    pairs: Vec<Pair>,
    stop: Stop,
    issues: Vec<Diagnostic>,
    failed: bool,
    held: Vec<Held>,
    index: HashMap<Vec<u8>, usize>,
}

fn detect(b: &[u8]) -> Result<(Encoding, usize), Error> {
    let reject = Err(Error::Rejected(Reject::Encoding));
    if b.len() <= 1 {
        return reject;
    }
    if b.len() > 3 && b[0] == 0xEF {
        return if b[1] == 0xBB && b[2] == 0xBF { Ok((Encoding::Utf8Bom, 3)) } else { reject };
    }
    if b[0] == b'"' {
        Ok((Encoding::Utf8, 0))
    } else if b.len() > 2 && b[0] == 0xFF && b[1] == 0xFE {
        Ok((Encoding::Utf16Le, 2))
    } else {
        reject
    }
}

/// The stored name and flags of a key, or the fatal error the engine stops on.
pub(crate) fn suffix(k: &[u8], english: bool) -> Result<(Vec<u8>, Flags), Fatal> {
    let mut flags = Flags::default();
    let keep = |flags| Ok((k.to_vec(), flags));
    let at = |j: usize| k.get(j).copied().unwrap_or(0);
    // The last `:` outside braces, never at position 0.
    let mut i = k.len();
    let mut depth = 0i32;
    let colon = loop {
        let c = at(i);
        if c == b':' && depth == 0 {
            break i;
        }
        if c == b'}' {
            depth += 1;
        }
        if i <= 1 {
            return keep(flags);
        }
        i -= 1;
        if c == b'{' {
            depth -= 1;
        }
    };
    if matches!(&k[colon..], b":help" | b":shorthelp" | b":name_ref") {
        return keep(flags);
    }
    let (mut context, mut gender) = (false, false);
    let mut cur = at(colon + 1);
    let mut q = colon + 1;
    while cur != 0 {
        q += 1;
        if at(q) == b'{' {
            let open = q + 1;
            let mut r = open;
            while at(r) != 0 && at(r) != b'}' {
                r += 1;
            }
            if at(r) == 0 || r == open {
                break;
            }
            q = r + 1;
            context = true;
            if english {
                return Err(Fatal::Context);
            }
        }
        match cur {
            b'f' => flags.f = true,
            b'g' if english => return Err(Fatal::G),
            b'p' if english => return Err(Fatal::P),
            b'g' | b'p' => {}
            b'l' => (flags.l, gender) = (true, true),
            b'n' => (flags.n, gender) = (true, true),
            other => return Err(Fatal::UsageChar(char::from(other))),
        }
        cur = at(q);
    }
    if !(context || gender) {
        return keep(flags);
    }
    let mut name = k[..colon].to_vec();
    if flags.f {
        name.extend_from_slice(b":f");
    }
    Ok((name, flags))
}

struct Reader<'a> {
    text: Text<'a>,
    options: &'a Options,
    lang: Lang,
    p: usize,
    line: usize,
    pairs: Vec<Pair>,
    issues: Vec<Diagnostic>,
    failed: bool,
    held: Vec<Held>,
    index: HashMap<Vec<u8>, usize>,
}

impl Reader<'_> {
    fn issue(&mut self, line: usize, issue: Issue) {
        self.issues.push(Diagnostic { line, issue });
    }

    fn locfail(&mut self, line: usize, l: Locfail) {
        self.issue(line, Issue::Locfail(l));
        self.failed = true;
    }

    fn end(&self, line: usize) -> Stop {
        if self.text.at(self.p) == 0 {
            Stop::End
        } else {
            Stop::Bare { line }
        }
    }

    fn span(&self, tok: &Tok) -> Option<Range<usize>> {
        tok.inner.as_ref().map(|r| self.text.byte(r.start)..self.text.byte(r.end))
    }

    // `named` is the stored name and flags; without it the name is the key.
    fn push(&mut self, key: Vec<u8>, named: Option<(Vec<u8>, Flags)>, value: &Tok, condition: Option<String>, fate: Fate, line: usize) {
        let value_span = self.span(value);
        let (name, flags) = named.unwrap_or_else(|| (key.clone(), Flags::default()));
        self.pairs.push(Pair { key, name, flags, value: value.bytes.clone(), condition, fate, line, value_span });
    }

    fn run(&mut self) -> Stop {
        let mut state = 0;
        let mut first = true;
        loop {
            let (key, line) = loop {
                self.text.skip_space(&mut self.p, &mut self.line);
                let line = self.line;
                let tok = self.text.token(&mut self.p, &mut self.line, KEY_ROOM, Braces::Close);
                if tok.bytes.is_empty() {
                    return self.end(line);
                }
                if tok.bytes == b"//" {
                    self.text.skip_comment(&mut self.p);
                    continue;
                }
                if tok.cut {
                    self.issue(line, Issue::KeyCut);
                }
                break (tok, line);
            };
            self.text.skip_space(&mut self.p, &mut self.line);
            let value = self.text.token(&mut self.p, &mut self.line, VALUE_ROOM, Braces::Both);
            if value.bytes.is_empty() && !value.quoted {
                let at = self.line;
                return self.end(at);
            }
            if value.cut {
                self.issue(line, Issue::ValueCut);
            }
            let open = value.bytes == b"{";
            let close = key.bytes == b"}";
            if state == 0 {
                if open {
                    state = 1;
                }
                continue;
            }
            if state == 1 {
                if key.bytes.eq_ignore_ascii_case(b"Language") {
                    first = false;
                    continue;
                }
                if key.bytes.eq_ignore_ascii_case(b"Tokens") && open {
                    (state, first) = (2, false);
                    continue;
                }
                if close {
                    return Stop::Closed { line };
                }
                if !first {
                    continue;
                }
                (state, first) = (2, false);
            }
            if close {
                return Stop::Closed { line };
            }
            if !self.lang.english && key.bytes.first() == Some(&b'[') && key.bytes.get(1..9).is_some_and(|s| s.eq_ignore_ascii_case(b"english]")) {
                self.push(key.bytes, None, &value, None, Fate::Dropped(Drop::EnglishOnly), line);
                continue;
            }
            self.text.skip_space(&mut self.p, &mut self.line);
            let mut condition = None;
            let mut holds = true;
            if let Some(c) = self.text.condition(&mut self.p) {
                if c.cut {
                    self.issue(line, Issue::ConditionCut);
                }
                let raw = String::from_utf8_lossy(&c.bytes).into_owned();
                // A condition that does not parse keeps the pair.
                holds = condition_holds(&raw, &self.options.symbols).unwrap_or(true);
                condition = Some(raw);
            }
            if !holds {
                self.push(key.bytes, None, &value, condition, Fate::Dropped(Drop::Condition), line);
                continue;
            }
            if let Err(f) = self.add(key.bytes, &value, condition, line) {
                self.issue(line, Issue::Fatal(f));
                return Stop::Fatal { line };
            }
        }
    }

    fn add(&mut self, key: Vec<u8>, value: &Tok, condition: Option<String>, line: usize) -> Result<(), Fatal> {
        if key.first() == Some(&b'#') {
            self.locfail(line, Locfail::Hash);
            self.push(key, None, value, condition, Fate::Dropped(Drop::Hash), line);
            return Ok(());
        }
        let (name, flags) = suffix(&key, self.lang.english)?;
        if flags.l && !flags.n {
            self.locfail(line, Locfail::PluralWithoutGender);
            self.push(key, Some((name, flags)), value, condition, Fate::Dropped(Drop::PluralWithoutGender), line);
            return Ok(());
        }
        let at = self.pairs.len();
        let fate = match self.index.get(&name.to_ascii_lowercase()).copied() {
            Some(t) => {
                let earlier = self.held[t].value;
                if self.pairs[earlier].value == value.bytes {
                    if !self.options.duplicate_tokens_fail {
                        self.held[t].winner = at;
                    }
                    Fate::Same
                } else if self.options.duplicate_tokens_fail {
                    self.locfail(line, Locfail::Duplicate);
                    Fate::Dropped(Drop::Duplicate)
                } else {
                    self.held[t].value = at;
                    self.held[t].winner = at;
                    self.check(&value.bytes, flags, line);
                    Fate::Overwrote { earlier }
                }
            }
            None => {
                self.index.insert(name.to_ascii_lowercase(), self.held.len());
                self.held.push(Held { named: at, value: at, winner: at });
                self.check(&value.bytes, flags, line);
                Fate::Stored
            }
        };
        self.push(key, Some((name, flags)), value, condition, fate, line);
        Ok(())
    }

    fn check(&mut self, value: &[u8], flags: Flags, line: usize) {
        let mut found = Vec::new();
        variant::check(value, flags, self.lang, &mut found);
        for l in found {
            self.locfail(line, l);
        }
    }
}

impl LocFile {
    pub fn parse(bytes: &[u8], options: &Options) -> Result<LocFile, Error> {
        if bytes.len() > options.max_len {
            return Err(Error::TooLarge { len: bytes.len(), max: options.max_len });
        }
        let (encoding, base) = detect(bytes)?;
        let text = match encoding {
            Encoding::Utf16Le => Text::wide(bytes, base),
            _ => Text::narrow(bytes, base),
        };
        let mut r = Reader {
            text,
            options,
            lang: Lang::of(&options.language),
            p: 0,
            line: 1,
            pairs: Vec::new(),
            issues: Vec::new(),
            failed: false,
            held: Vec::new(),
            index: HashMap::new(),
        };
        let stop = r.run();
        Ok(LocFile {
            bytes: bytes.to_vec(),
            encoding,
            options: options.clone(),
            pairs: r.pairs,
            stop,
            issues: r.issues,
            failed: r.failed,
            held: r.held,
            index: r.index,
        })
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    /// The file's bytes, edits included.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.bytes.clone()
    }

    /// Every pair read in the token block, in file order, dropped ones included.
    pub fn pairs(&self) -> &[Pair] {
        &self.pairs
    }

    pub fn stop(&self) -> Stop {
        self.stop
    }

    pub fn issues(&self) -> &[Diagnostic] {
        &self.issues
    }

    /// The token name the game dies on, if any.
    pub fn fatal(&self) -> Option<Diagnostic> {
        self.issues.iter().copied().find(|d| matches!(d.issue, Issue::Fatal(_)))
    }

    /// Whether loading this file returns failure (a `LOCFAIL`); the stored tokens stay.
    pub fn reports_failure(&self) -> bool {
        self.failed
    }

    fn held(&self, name: &str) -> Option<&Held> {
        self.held_bytes(name.as_bytes())
    }

    fn held_bytes(&self, name: &[u8]) -> Option<&Held> {
        self.index.get(&name.to_ascii_lowercase()).map(|&t| &self.held[t])
    }

    /// The value the engine holds for a stored name, case ignored.
    pub fn get(&self, name: &str) -> Option<Cow<'_, str>> {
        self.get_bytes(name).map(String::from_utf8_lossy)
    }

    pub fn get_bytes(&self, name: &str) -> Option<&[u8]> {
        self.held(name).map(|h| self.pairs[h.value].value_bytes())
    }

    /// The pair whose value decides the token: the one to edit.
    pub fn winner(&self, name: &str) -> Option<usize> {
        self.held(name).map(|h| h.winner)
    }

    /// Stored tokens, in the order the names first appear.
    pub fn tokens(&self) -> impl Iterator<Item = Token<'_>> + '_ {
        self.held.iter().map(|h| self.token(h))
    }

    fn token(&self, h: &Held) -> Token<'_> {
        let named = &self.pairs[h.named];
        Token { name: named.name(), flags: named.flags(), value: self.pairs[h.value].value() }
    }
}

/// A stored token: its name and flags as the pair that named it first gave them, and the value held.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Token<'a> {
    pub name: Cow<'a, str>,
    pub flags: Flags,
    pub value: Cow<'a, str>,
}

/// Files loaded into one table in order, as the game loads the English file and then its language's over it: a
/// later file's value replaces an earlier one, a token it lacks or refuses keeps the earlier value.
#[derive(Debug, Clone)]
pub struct Layers<'a> {
    files: Vec<&'a LocFile>,
}

impl<'a> Layers<'a> {
    pub fn new(files: impl IntoIterator<Item = &'a LocFile>) -> Self {
        Layers { files: files.into_iter().collect() }
    }

    /// The index of the file whose value the game shows.
    pub fn source(&self, name: &str) -> Option<usize> {
        self.source_bytes(name.as_bytes())
    }

    fn source_bytes(&self, name: &[u8]) -> Option<usize> {
        self.files.iter().rposition(|f| f.held_bytes(name).is_some())
    }

    pub fn get(&self, name: &str) -> Option<Cow<'a, str>> {
        self.get_bytes(name).map(String::from_utf8_lossy)
    }

    pub fn get_bytes(&self, name: &str) -> Option<&'a [u8]> {
        self.files[self.source(name)?].get_bytes(name)
    }

    /// Every token, in the order the names first appear across the files; the first file to name one gives its
    /// name and flags.
    pub fn tokens(&self) -> impl Iterator<Item = Token<'a>> + '_ {
        let mut seen = std::collections::HashSet::new();
        self.files.iter().flat_map(|f| f.held.iter().map(move |h| (*f, h))).filter_map(move |(f, h)| {
            let named = &f.pairs[h.named];
            if !seen.insert(named.name_bytes().to_ascii_lowercase()) {
                return None;
            }
            let src = self.files[self.source_bytes(named.name_bytes())?];
            let value = String::from_utf8_lossy(src.pairs[src.held_bytes(named.name_bytes())?.value].value_bytes());
            Some(Token { name: named.name(), flags: named.flags(), value })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(k: &str, english: bool) -> Result<(String, Flags), Fatal> {
        suffix(k.as_bytes(), english).map(|(n, f)| (String::from_utf8(n).unwrap(), f))
    }

    #[test]
    fn suffixes() {
        assert_eq!(name("hero_x:n", true).unwrap().0, "hero_x");
        assert_eq!(name("a:b:n", true).unwrap().0, "a:b");
        assert_eq!(name("x:nf", true).unwrap().0, "x:f");
        assert_eq!(name("x:f", true).unwrap().0, "x:f");
        assert_eq!(name(":n", true).unwrap().0, ":n");
        assert_eq!(name("x:help", true).unwrap().0, "x:help");
        assert_eq!(name("x:shorthelp", true).unwrap().0, "x:shorthelp");
        assert_eq!(name("x{a:b}", true).unwrap().0, "x{a:b}");
        assert_eq!(name("x:n{}", true).unwrap().0, "x:n{}");
        assert_eq!(name("x:n{", false).unwrap().0, "x:n{");
        assert_eq!(name("x:n{c}", false).unwrap().0, "x");
        assert_eq!(name("x:f{c}", false).unwrap().0, "x:f");
        assert_eq!(name("x:Help", true), Err(Fatal::UsageChar('H')));
        assert_eq!(name("x:n{c}", true), Err(Fatal::Context));
        assert_eq!(name("x:gp", false).unwrap().0, "x:gp");
    }
}
