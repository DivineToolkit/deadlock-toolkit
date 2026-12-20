//! The localizer's tokens, over UTF-8 bytes or UTF-16 units alike. Tokens come out as UTF-8 bytes.

use std::ops::Range;

pub(crate) const KEY_ROOM: usize = 128;
pub(crate) const VALUE_ROOM: usize = 24576;
pub(crate) const COND_ROOM: usize = 200;

pub(crate) enum Units<'a> {
    Narrow(&'a [u8]),
    Wide(Vec<u16>),
}

/// The text after the byte order mark.
pub(crate) struct Text<'a> {
    units: Units<'a>,
    /// Bytes before unit 0.
    base: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Tok {
    pub(crate) bytes: Vec<u8>,
    pub(crate) quoted: bool,
    pub(crate) cut: bool,
    /// Units between the quotes, when the closing quote is there.
    pub(crate) inner: Option<Range<usize>>,
}

/// Which braces stand alone as a token.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Braces {
    Close,
    Both,
}

fn is_space(c: u32) -> bool {
    matches!(c, 9..=13 | 32)
}

// A lone `{` or `}` must be followed by one of these.
fn ends_brace(c: u32) -> bool {
    c == 0 || is_space(c)
}

/// Room for UTF-8 bytes, one byte kept for the terminator, as the engine's fixed buffers.
struct Out {
    bytes: Vec<u8>,
    room: usize,
    cut: bool,
}

impl Out {
    fn new(room: usize) -> Self {
        Out { bytes: Vec::new(), room, cut: false }
    }

    fn byte(&mut self, b: u8) {
        if self.room > 1 {
            self.bytes.push(b);
            self.room -= 1;
        } else {
            self.cut = true;
        }
    }

    fn char(&mut self, c: char) {
        let mut buf = [0; 4];
        let s = c.encode_utf8(&mut buf);
        if s.len() == 1 {
            self.byte(s.as_bytes()[0]);
        } else if self.room > s.len() {
            self.bytes.extend_from_slice(s.as_bytes());
            self.room -= s.len();
        } else {
            self.cut = true;
            self.room = 0;
        }
    }
}

// A cut in UTF-8 text drops a character it split.
fn trim_partial(b: &mut Vec<u8>) {
    let n = b.len();
    let mut i = n;
    while i > 0 && n - i < 3 && b[i - 1] & 0xC0 == 0x80 {
        i -= 1;
    }
    let Some(&lead) = i.checked_sub(1).and_then(|j| b.get(j)) else { return };
    let need = match lead {
        0xF0.. => 4,
        0xE0.. => 3,
        0xC0.. => 2,
        _ => 1,
    };
    if need > 1 && n - (i - 1) < need {
        b.truncate(i - 1);
    }
}

impl<'a> Text<'a> {
    pub(crate) fn narrow(bytes: &'a [u8], base: usize) -> Self {
        Text { units: Units::Narrow(&bytes[base..]), base }
    }

    pub(crate) fn wide(bytes: &[u8], base: usize) -> Text<'static> {
        let body = &bytes[base..];
        let (pairs, rest) = body.as_chunks::<2>();
        let mut units: Vec<u16> = pairs.iter().map(|&p| u16::from_le_bytes(p)).collect();
        // An odd last byte meets the zero padding after the buffer.
        if let [b] = rest {
            units.push(u16::from(*b));
        }
        Text { units: Units::Wide(units), base }
    }

    pub(crate) fn is_wide(&self) -> bool {
        matches!(self.units, Units::Wide(_))
    }

    pub(crate) fn at(&self, i: usize) -> u32 {
        match &self.units {
            Units::Narrow(b) => b.get(i).map_or(0, |&c| c.into()),
            Units::Wide(w) => w.get(i).map_or(0, |&c| c.into()),
        }
    }

    /// The byte offset of unit `i` in the whole file.
    pub(crate) fn byte(&self, i: usize) -> usize {
        self.base + if self.is_wide() { 2 * i } else { i }
    }

    // A UTF-16 character at `i` and its unit count; a lone surrogate reads as `?`.
    fn wide_char(&self, i: usize) -> (char, usize) {
        let u = self.at(i);
        if (0xD800..0xDC00).contains(&u) {
            let lo = self.at(i + 1);
            if (0xDC00..0xE000).contains(&lo) {
                let c = 0x10000 + ((u - 0xD800) << 10) + (lo - 0xDC00);
                return (char::from_u32(c).unwrap_or('?'), 2);
            }
        }
        (char::from_u32(u).unwrap_or('?'), 1)
    }

    // One character of content: a byte, or a UTF-16 character as UTF-8.
    fn put(&self, p: &mut usize, out: &mut Out) {
        let c = self.at(*p);
        if c < 0x80 || !self.is_wide() {
            out.byte(c as u8);
            *p += 1;
        } else {
            let (ch, n) = self.wide_char(*p);
            out.char(ch);
            *p += n;
        }
    }

    pub(crate) fn skip_space(&self, p: &mut usize, line: &mut usize) {
        while is_space(self.at(*p)) {
            if self.at(*p) == 10 {
                *line += 1;
            }
            *p += 1;
        }
    }

    /// A `//` comment runs to a line feed or a carriage return, which stays.
    pub(crate) fn skip_comment(&self, p: &mut usize) {
        while !matches!(self.at(*p), 0 | 10 | 13) {
            *p += 1;
        }
    }

    /// The key or value token at `p`: quoted, `//`, or a lone brace; anything else is empty and ends the file.
    pub(crate) fn token(&self, p: &mut usize, line: &mut usize, room: usize, braces: Braces) -> Tok {
        let c = self.at(*p);
        let mut out = Out::new(room);
        let mut tok = Tok::default();
        if c == u32::from(b'/') && self.at(*p + 1) == u32::from(b'/') {
            *p += 2;
            tok.bytes = b"//".to_vec();
            return tok;
        }
        if c == u32::from(b'"') {
            *p += 1;
            let start = *p;
            loop {
                let c = self.at(*p);
                if c == 0 || c == u32::from(b'"') {
                    break;
                }
                if c == u32::from(b'\\') {
                    match self.at(*p + 1) {
                        0x6E => {
                            out.byte(b'\n');
                            *p += 2;
                            continue;
                        }
                        n @ (0x22 | 0x5C) => {
                            out.byte(n as u8);
                            *p += 2;
                            continue;
                        }
                        _ => {}
                    }
                }
                if c == 10 {
                    *line += 1;
                }
                self.put(p, &mut out);
            }
            let end = *p;
            if self.at(*p) == u32::from(b'"') {
                *p += 1;
                tok.inner = Some(start..end);
            }
            tok.quoted = true;
        } else if (c == u32::from(b'}') || (braces == Braces::Both && c == u32::from(b'{'))) && ends_brace(self.at(*p + 1)) {
            out.byte(c as u8);
            *p += 1;
        }
        tok.cut = out.cut;
        tok.bytes = out.bytes;
        if tok.cut && !self.is_wide() {
            trim_partial(&mut tok.bytes);
        }
        tok
    }

    /// A condition at `p`, `[$..]` or `[!$..]`, read to the next whitespace; `None` when there is none.
    pub(crate) fn condition(&self, p: &mut usize) -> Option<Tok> {
        let dollar = |i: usize| self.at(i) == u32::from(b'$');
        let found = self.at(*p) == u32::from(b'[') && (dollar(*p + 1) || (self.at(*p + 1) == u32::from(b'!') && dollar(*p + 2)));
        if !found {
            return None;
        }
        let mut out = Out::new(COND_ROOM);
        while !ends_brace(self.at(*p)) {
            self.put(p, &mut out);
        }
        let mut tok = Tok { cut: out.cut, bytes: out.bytes, ..Tok::default() };
        if tok.cut && !self.is_wide() {
            trim_partial(&mut tok.bytes);
        }
        Some(tok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_characters_are_trimmed() {
        let mut b = "aé".as_bytes()[..2].to_vec();
        trim_partial(&mut b);
        assert_eq!(b, b"a");
        let mut b = "a\u{1F600}".as_bytes()[..4].to_vec();
        trim_partial(&mut b);
        assert_eq!(b, b"a");
        let mut b = "aé".as_bytes().to_vec();
        trim_partial(&mut b);
        assert_eq!(b, "aé".as_bytes());
    }

    #[test]
    fn lone_surrogates_read_as_question_marks() {
        let t = Text::wide(&[0x3D, 0xD8, 0x41, 0x00], 0);
        assert_eq!(t.wide_char(0), ('?', 1));
        assert_eq!(t.wide_char(1), ('A', 1));
    }
}
