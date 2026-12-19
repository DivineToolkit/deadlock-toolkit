//! Edits that keep the layout around them: new pairs copy their neighbours' indentation and line endings.

use crate::doc::MAX_DEPTH_LIMIT;
use crate::doc::{Block, Document, Pair, Token, Value};
use crate::error::EditError;
use crate::lex::{is_space, quoted_end, Breaks};

/// The value of a new pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum New<'a> {
    Text(&'a str),
    /// An empty block.
    Block,
}

impl Token {
    /// `text` in quotes. With escapes, `\`, `"`, line feeds, tabs and carriage returns are escaped;
    /// without, `text` must not hold a quote.
    pub(crate) fn quote(text: &str, escapes: bool) -> Result<Token, EditError> {
        if text.contains('\0') {
            return Err(EditError::Nul(text.to_owned()));
        }
        let mut raw = Vec::with_capacity(text.len() + 2);
        raw.push(b'"');
        if escapes {
            for b in text.bytes() {
                match b {
                    b'\\' => raw.extend_from_slice(b"\\\\"),
                    b'"' => raw.extend_from_slice(b"\\\""),
                    b'\n' => raw.extend_from_slice(b"\\n"),
                    b'\t' => raw.extend_from_slice(b"\\t"),
                    b'\r' => raw.extend_from_slice(b"\\r"),
                    _ => raw.push(b),
                }
            }
        } else if text.contains('"') {
            return Err(EditError::Unquotable(text.to_owned()));
        } else {
            raw.extend_from_slice(text.as_bytes());
        }
        raw.push(b'"');
        Ok(Token { raw, escapes })
    }

    /// `text` bare when this token is bare and `text` reads back the same, else quoted.
    fn like(&self, text: &str) -> Result<Token, EditError> {
        let bare =
            !text.is_empty() && !text.starts_with("//") && !text.bytes().any(|b| is_space(b) || matches!(b, 0 | b'"' | b'=' | b'{' | b'}' | b'[' | b'\\'));
        if !self.is_quoted() && bare {
            Ok(Token { raw: text.as_bytes().to_vec(), escapes: self.escapes })
        } else {
            Token::quote(text, self.escapes)
        }
    }
}

impl Pair {
    /// Replaces the text value. A bare value stays bare when it can; quoted values are escaped.
    pub fn set_text(&mut self, text: &str) -> Result<(), EditError> {
        let key = self.key().into_owned();
        match &mut self.value {
            Value::Text(t) => {
                *t = t.like(text)?;
                Ok(())
            }
            Value::Block(_) => Err(EditError::NotText { path: vec![key] }),
        }
    }

    /// Replaces the text value with `raw` between quotes, written as given.
    pub fn set_raw(&mut self, raw: &str) -> Result<(), EditError> {
        let key = self.key().into_owned();
        let Value::Text(t) = &mut self.value else { return Err(EditError::NotText { path: vec![key] }) };
        if raw.contains('\0') {
            return Err(EditError::Nul(raw.to_owned()));
        }
        let quoted = [b"\"", raw.as_bytes(), b"\""].concat();
        if quoted_end(&quoted, 0, t.escapes) != Some(quoted.len()) {
            return Err(EditError::BadRaw(raw.to_owned()));
        }
        *t = Token { raw: quoted, escapes: t.escapes };
        Ok(())
    }
}

// Start of a line break: the `\r` of `\r\n`, else the `\n`.
fn break_start(b: &[u8], n: usize) -> usize {
    if n > 0 && b[n - 1] == b'\r' {
        n - 1
    } else {
        n
    }
}

// Line breaks are those a comment does not continue over, as the lexer sees them.
fn first_break(b: &[u8]) -> Option<usize> {
    Breaks::new(b).next().map(|n| break_start(b, n))
}

fn last_break(b: &[u8]) -> Option<usize> {
    Breaks::new(b).last().map(|n| break_start(b, n))
}

/// What follows the last line break: the indentation of the next token.
fn indent(b: &[u8]) -> Option<&[u8]> {
    Breaks::new(b).last().map(|n| &b[n + 1..])
}

/// The lead of a pair placed before the text `t`: `t` up to its first line break stays above, the rest stays with its pair.
fn split_line(t: &mut Vec<u8>, fresh: Vec<u8>, line: Option<&[u8]>) -> Vec<u8> {
    match first_break(t) {
        Some(at) => {
            let rest = t.split_off(at);
            let mut lead = std::mem::replace(t, rest);
            lead.extend(fresh);
            lead
        }
        // A comment with no line break after it would swallow the new pair.
        None if Breaks::new(t).ends_in_comment() => {
            let mut lead = std::mem::take(t);
            lead.extend(line.unwrap_or(b"\n"));
            lead
        }
        None => fresh,
    }
}

impl Block {
    /// The line break and indentation of a pair in this block, or `None` when the block is on one line.
    fn line_start(&self) -> Option<Vec<u8>> {
        let mut trivia = self.pairs.iter().map(|p| p.lead.as_slice()).chain([self.end.as_slice()]);
        let nl: &[u8] = trivia.find_map(|t| first_break(t).map(|at| &t[at..at + 1]))?;
        let nl: &[u8] = if nl == b"\r" { b"\r\n" } else { b"\n" };
        let ind = if self.top {
            Vec::new()
        } else if let Some(i) = self.pairs.iter().find_map(|p| indent(&p.lead)) {
            i.to_vec()
        } else {
            [indent(&self.end).unwrap_or_default(), self.unit.bytes()].concat()
        };
        Some([nl, &ind].concat())
    }

    /// Spacing between key and text value, as the first such pair has it.
    fn text_gap(&self) -> Vec<u8> {
        let plain = |p: &&Pair| matches!(p.value, Value::Text(_)) && p.pre.is_none() && !p.gap.is_empty() && p.gap.iter().all(|&c| c == b' ' || c == b'\t');
        self.pairs.iter().find(plain).map_or_else(|| b"\t".to_vec(), |p| p.gap.clone())
    }

    /// Inserts `key value` before the pair at `index` (`index == len` appends) and returns it.
    pub fn insert(&mut self, index: usize, key: &str, value: New<'_>) -> Result<&mut Pair, EditError> {
        if index > self.pairs.len() {
            return Err(EditError::Index { index, len: self.pairs.len() });
        }
        let key = Token::quote(key, self.escapes)?;
        let line = self.line_start();
        let (gap, value) = match value {
            New::Text(text) => (self.text_gap(), Value::Text(Token::quote(text, self.escapes)?)),
            New::Block => {
                if usize::from(self.depth) >= MAX_DEPTH_LIMIT {
                    return Err(EditError::TooDeep { max: MAX_DEPTH_LIMIT });
                }
                let (gap, end) = match &line {
                    Some(l) => (l.clone(), l.clone()),
                    None => (b" ".to_vec(), Vec::new()),
                };
                let (depth, unit) = (self.depth + 1, self.unit);
                (gap, Value::Block(Block { pairs: Vec::new(), end, top: false, escapes: self.escapes, depth, unit }))
            }
        };
        let fresh = match &line {
            Some(l) => l.clone(),
            None if self.top && self.pairs.is_empty() => Vec::new(),
            None => b" ".to_vec(),
        };
        let lead = match self.pairs.get_mut(index) {
            Some(next) => split_line(&mut next.lead, fresh, line.as_deref()),
            None => split_line(&mut self.end, fresh, line.as_deref()),
        };
        if line.is_none() && !self.top && self.end.is_empty() {
            self.end = b" ".to_vec();
        }
        self.pairs.insert(index, Pair { lead, key, pre: None, gap, value, post: None });
        Ok(&mut self.pairs[index])
    }

    /// Appends `key value` and returns it.
    pub fn push(&mut self, key: &str, value: New<'_>) -> Result<&mut Pair, EditError> {
        self.insert(self.pairs.len(), key, value)
    }

    /// Removes the pair at `index` with its line: the indentation before it and a comment after it on the same line.
    pub fn remove(&mut self, index: usize) -> Option<Pair> {
        if index >= self.pairs.len() {
            return None;
        }
        let mut pair = self.pairs.remove(index);
        let on_a_pair = index < self.pairs.len();
        let next = match self.pairs.get_mut(index) {
            Some(p) => &mut p.lead,
            None => &mut self.end,
        };
        // A comment that runs to the end of the file belongs to the last pair's line.
        if !on_a_pair && first_break(next).is_none() && Breaks::new(next).ends_in_comment() {
            next.clear();
        }
        if let Some(at) = last_break(&pair.lead) {
            match first_break(next) {
                // The rest of the removed pair's line goes with it.
                Some(first) => {
                    let mut kept: Vec<u8> = pair.lead.drain(..at).collect();
                    next.drain(..first);
                    kept.append(next);
                    *next = kept;
                }
                // The next pair was on the same line, so it takes the place of the one removed.
                None if on_a_pair => *next = std::mem::take(&mut pair.lead),
                // A comment above the pair must not run into what follows.
                None if Breaks::new(&pair.lead[..at]).ends_in_comment() => *next = [pair.lead.as_slice(), next.as_slice()].concat(),
                None => {
                    let mut kept: Vec<u8> = pair.lead.drain(..at).collect();
                    kept.append(next);
                    *next = kept;
                }
            }
        } else if let Some(first) = first_break(next) {
            // The pair started its line, so its own trailing comment goes with it, and the file's first line with it.
            let eol = if next[first] == b'\r' { 2 } else { 1 };
            next.drain(..if index == 0 && self.top { first + eol } else { first });
        }
        Some(pair)
    }
}

fn owned(path: &[&str]) -> Vec<String> {
    path.iter().map(|s| (*s).to_owned()).collect()
}

impl Document {
    /// Sets the text at `path`; see [`Pair::set_text`].
    pub fn set_text(&mut self, path: &[&str], text: &str) -> Result<(), EditError> {
        let pair = self.get_mut(path).ok_or_else(|| EditError::NotFound { path: owned(path) })?;
        pair.set_text(text).map_err(|e| match e {
            EditError::NotText { .. } => EditError::NotText { path: owned(path) },
            other => other,
        })
    }

    /// The block at `path`; the empty path is the top level.
    pub fn block_mut(&mut self, path: &[&str]) -> Result<&mut Block, EditError> {
        if path.is_empty() {
            return Ok(self.root_mut());
        }
        let pair = self.get_mut(path).ok_or_else(|| EditError::NotFound { path: owned(path) })?;
        pair.block_mut().ok_or_else(|| EditError::NotABlock { path: owned(path) })
    }

    /// Removes the first pair at `path` with its line; see [`Block::remove`].
    pub fn remove(&mut self, path: &[&str]) -> Result<Pair, EditError> {
        let not_found = || EditError::NotFound { path: owned(path) };
        let (last, parents) = path.split_last().ok_or_else(not_found)?;
        let block = self.block_mut(parents)?;
        let index = block.position(last).ok_or_else(not_found)?;
        block.remove(index).ok_or_else(not_found)
    }
}
