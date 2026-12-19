//! One token at a time, by the engine's rules; together the tokens cover every byte of the text.

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Space,
    Comment,
    Open,
    Close,
    Equals,
    Quoted,
    Bare,
    Cond,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Tok {
    pub(crate) kind: Kind,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

pub(crate) fn is_space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | 0x0B | 0x0C | b'\r' | b' ')
}

/// The token starting at `at`, or `None` at the end of the text.
pub(crate) fn token_at(src: &[u8], at: usize, escapes: bool) -> Result<Option<Tok>> {
    let Some(&b) = src.get(at) else { return Ok(None) };
    let (kind, end) = match b {
        0 => return Err(Error::Nul { line: line_at(src, at) }),
        _ if is_space(b) => (Kind::Space, at + src[at..].iter().take_while(|&&c| is_space(c)).count()),
        b'/' if src.get(at + 1) == Some(&b'/') => (Kind::Comment, comment_end(src, at)),
        b'{' => (Kind::Open, at + 1),
        b'}' => (Kind::Close, at + 1),
        b'=' => (Kind::Equals, at + 1),
        b'"' => match quoted_end(src, at, escapes) {
            Some(end) => (Kind::Quoted, end),
            None => return Err(unclosed(src, at)),
        },
        _ => bare_end(src, at),
    };
    Ok(Some(Tok { kind, start: at, end }))
}

/// A comment runs to a line feed that does not follow a backslash.
fn comment_end(src: &[u8], at: usize) -> usize {
    let mut i = at + 2;
    while let Some(&c) = src.get(i) {
        if c == b'\n' && src[i - 1] != b'\\' {
            break;
        }
        i += 1;
    }
    i
}

/// The line feeds in whitespace and comments that end a line: a comment goes on past one that follows a backslash.
pub(crate) struct Breaks<'a> {
    b: &'a [u8],
    i: usize,
    in_comment: bool,
}

impl<'a> Breaks<'a> {
    pub(crate) fn new(b: &'a [u8]) -> Self {
        Breaks { b, i: 0, in_comment: false }
    }

    /// Whether `b` ends inside a comment, so that anything appended to it would be part of the comment.
    pub(crate) fn ends_in_comment(mut self) -> bool {
        self.by_ref().for_each(drop);
        self.in_comment
    }
}

impl Iterator for Breaks<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        while let Some(&c) = self.b.get(self.i) {
            let at = self.i;
            self.i += 1;
            if self.in_comment {
                if c == b'\n' && at.checked_sub(1).and_then(|p| self.b.get(p)) != Some(&b'\\') {
                    self.in_comment = false;
                    return Some(at);
                }
            } else if c == b'\n' {
                return Some(at);
            } else if c == b'/' && self.b.get(self.i) == Some(&b'/') {
                self.in_comment = true;
                self.i += 1;
            }
        }
        None
    }
}

/// A bare token; one holding `[...]` is a condition and may have spaces inside the brackets.
fn bare_end(src: &[u8], at: usize) -> (Kind, usize) {
    let (mut open, mut cond, mut i) = (false, false, at);
    while let Some(&c) = src.get(i) {
        if matches!(c, 0 | b'"' | b'=' | b'{' | b'}') || (is_space(c) && !open) {
            break;
        }
        if c == b'[' {
            open = true;
        } else if c == b']' && open {
            open = false;
            cond = true;
        }
        i += 1;
    }
    (if cond { Kind::Cond } else { Kind::Bare }, i)
}

/// The index after the closing quote of the string opened at `open`; `None` at a NUL or the end of the text.
/// With `escapes` a backslash hides the byte after it.
pub(crate) fn quoted_end(src: &[u8], open: usize, escapes: bool) -> Option<usize> {
    let mut i = open + 1;
    while let Some(&b) = src.get(i) {
        match b {
            0 => return None,
            b'\\' if escapes => {
                if src.get(i + 1) == Some(&0) {
                    return None;
                }
                i += 2;
            }
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn unclosed(src: &[u8], open: usize) -> Error {
    match src[open..].iter().position(|&c| c == 0) {
        Some(nul) => Error::Nul { line: line_at(src, open + nul) },
        None => Error::Unclosed { line: line_at(src, open), what: "a quoted string" },
    }
}

pub(crate) fn line_at(src: &[u8], at: usize) -> usize {
    1 + src[..at.min(src.len())].iter().filter(|&&b| b == b'\n').count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &[u8], escapes: bool) -> Vec<(Kind, &[u8])> {
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(t) = token_at(src, at, escapes).unwrap() {
            out.push((t.kind, &src[t.start..t.end]));
            at = t.end;
        }
        out
    }

    #[test]
    fn tokens_cover_every_byte() {
        use Kind::*;
        let src = b"key \"q \\\" v\"{}=[$WIN32 X]a[b] // c\\\nstill\n/x";
        let want: Vec<(Kind, &[u8])> = vec![
            (Bare, b"key"),
            (Space, b" "),
            (Quoted, b"\"q \\\" v\""),
            (Open, b"{"),
            (Close, b"}"),
            (Equals, b"="),
            (Cond, b"[$WIN32 X]a[b]"),
            (Space, b" "),
            (Comment, b"// c\\\nstill"),
            (Space, b"\n"),
            (Bare, b"/x"),
        ];
        assert_eq!(kinds(src, true), want);
    }

    #[test]
    fn without_escapes_a_backslash_ends_nothing() {
        assert_eq!(kinds(b"\"\\\" x", false), vec![(Kind::Quoted, &b"\"\\\""[..]), (Kind::Space, b" "), (Kind::Bare, b"x")]);
        assert!(matches!(token_at(b"\"\\\" x", 0, true), Err(Error::Unclosed { line: 1, .. })));
    }

    #[test]
    fn breaks_skip_the_line_feeds_a_comment_continues_over() {
        let b = b"\n // a\\\nb\\\nc\n\t// d\n";
        assert_eq!(Breaks::new(b).collect::<Vec<_>>(), [0, 12, 18]);
        assert!(!Breaks::new(b).ends_in_comment());
        assert!(Breaks::new(b" // x").ends_in_comment());
        assert!(Breaks::new(b" // x\\\n").ends_in_comment());
        assert!(!Breaks::new(b" /").ends_in_comment());
    }

    #[test]
    fn nul_bytes_are_errors() {
        assert!(matches!(token_at(b"\n\0", 1, true), Err(Error::Nul { line: 2 })));
        assert!(matches!(token_at(b"\"a\0\"", 0, true), Err(Error::Nul { line: 1 })));
        assert_eq!(token_at(b"a\0", 0, true).unwrap().unwrap().end, 1);
    }

    #[test]
    fn bare_tokens_stop_where_the_engine_stops() {
        for (src, len) in [(&b"ab\"c"[..], 2), (b"ab{", 2), (b"ab}", 2), (b"ab=c", 2), (b"ab\tc", 2), (b"a//b c", 4), (b"[x y", 4)] {
            assert_eq!(token_at(src, 0, true).unwrap().unwrap().end, len, "{src:?}");
        }
    }
}
