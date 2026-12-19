//! Property paths in the game's own form: `m_Operators[3].m_Color`.

use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Seg {
    Key(String),
    Index(usize),
}

/// A path from the root; the empty path is the root itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Path(pub Vec<Seg>);

impl Path {
    pub fn root() -> Self {
        Path(Vec::new())
    }

    pub fn segs(&self) -> &[Seg] {
        &self.0
    }

    pub fn key(mut self, k: impl Into<String>) -> Self {
        self.0.push(Seg::Key(k.into()));
        self
    }

    pub fn index(mut self, i: usize) -> Self {
        self.0.push(Seg::Index(i));
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("bad path {text:?} at byte {at}")]
pub struct PathError {
    pub text: String,
    pub at: usize,
}

impl FromStr for Path {
    type Err = PathError;

    fn from_str(text: &str) -> Result<Self, PathError> {
        let bad = |at| PathError { text: text.to_owned(), at };
        let b = text.as_bytes();
        let mut segs = Vec::new();
        let mut i = 0;
        // A key must start the path or follow a dot; an index may follow anything but a dot.
        let mut want_key = true;
        while i < b.len() {
            match b[i] {
                b'[' if !want_key || segs.is_empty() => {
                    let close = text[i..].find(']').map(|n| i + n).ok_or(bad(i))?;
                    let digits = &text[i + 1..close];
                    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
                        return Err(bad(i + 1));
                    }
                    segs.push(Seg::Index(digits.parse().map_err(|_| bad(i + 1))?));
                    i = close + 1;
                    want_key = false;
                }
                b'.' if !want_key && i + 1 < b.len() => {
                    i += 1;
                    want_key = true;
                }
                _ if want_key => {
                    let end = text[i..].find(['.', '[', ']']).map_or(b.len(), |n| i + n);
                    if end == i {
                        return Err(bad(i));
                    }
                    segs.push(Seg::Key(text[i..end].to_owned()));
                    i = end;
                    want_key = false;
                }
                _ => return Err(bad(i)),
            }
        }
        if want_key && !segs.is_empty() {
            return Err(bad(b.len()));
        }
        Ok(Path(segs))
    }
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, s) in self.0.iter().enumerate() {
            match s {
                Seg::Key(k) if i == 0 => f.write_str(k)?,
                Seg::Key(k) => write!(f, ".{k}")?,
                Seg::Index(n) => write!(f, "[{n}]")?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_game_form() {
        let p: Path = "m_Operators[3].m_Color".parse().unwrap();
        assert_eq!(p, Path::root().key("m_Operators").index(3).key("m_Color"));
        assert_eq!(p.to_string(), "m_Operators[3].m_Color");
        let q: Path = "a[0][12].b".parse().unwrap();
        assert_eq!(q.segs(), &[Seg::Key("a".into()), Seg::Index(0), Seg::Index(12), Seg::Key("b".into())]);
        assert_eq!("[2]".parse::<Path>().unwrap(), Path::root().index(2));
        assert_eq!("".parse::<Path>().unwrap(), Path::root());
    }

    #[test]
    fn rejects_malformed_text() {
        for (text, at) in [("a..b", 2), ("a.", 1), (".a", 0), ("a[x]", 2), ("a[1", 1), ("a]", 1), ("a[1]b", 4)] {
            assert_eq!(text.parse::<Path>(), Err(PathError { text: text.into(), at }), "{text}");
        }
    }

    #[test]
    fn never_panics_on_odd_input() {
        let huge = format!("a[{}]", "9".repeat(40));
        for text in [".", "[", "]", "[]", "[]]", "a.[1]", "a[-1]", "a[+1]", "a[ 1]", "a[1].", "a[1]]", "a[[1]]", "é[1", "[é]", "a.é.", &huge, "\0", "a b"] {
            let r = text.parse::<Path>();
            if let Ok(p) = r {
                assert_eq!(p.to_string().parse::<Path>().unwrap(), p, "{text:?}");
            }
        }
        assert!(huge.parse::<Path>().is_err());
        assert!("a[]".parse::<Path>().is_err());
        assert!("a[+1]".parse::<Path>().is_err());
        assert!("a.[1]".parse::<Path>().is_err());
        assert_eq!("é.ü[7]".parse::<Path>().unwrap(), Path::root().key("é").key("ü").index(7));
    }
}
