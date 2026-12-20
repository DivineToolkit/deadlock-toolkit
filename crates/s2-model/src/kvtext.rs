//! A small reader for KV3 text, enough to find names in a model's key-value text.

/// A KV3 text value; numbers, booleans and blobs are kept as their text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Text {
    Object(Vec<(String, Text)>),
    Array(Vec<Text>),
    Str(String),
    Other(String),
}

impl Text {
    pub(crate) fn get(&self, key: &str) -> Option<&Text> {
        match self {
            Text::Object(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Text::Str(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn members(&self) -> &[(String, Text)] {
        match self {
            Text::Object(m) => m,
            _ => &[],
        }
    }

    pub(crate) fn items(&self) -> &[Text] {
        match self {
            Text::Array(a) => a,
            _ => &[],
        }
    }
}

const MAX_DEPTH: usize = 64;

struct P<'a> {
    s: &'a [u8],
    at: usize,
}

type R<T> = Result<T, &'static str>;

impl P<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn skip(&mut self) -> R<()> {
        loop {
            match self.peek() {
                Some(c) if c.is_ascii_whitespace() || c == b',' => self.at += 1,
                Some(b'/') if self.s.get(self.at + 1) == Some(&b'/') => {
                    while self.peek().is_some_and(|c| c != b'\n') {
                        self.at += 1;
                    }
                }
                Some(b'/') if self.s.get(self.at + 1) == Some(&b'*') => {
                    let rest = self.s.get(self.at + 2..).unwrap_or(&[]);
                    let end = rest.windows(2).position(|w| w == b"*/").ok_or("unterminated comment")?;
                    self.at += end + 4;
                }
                Some(b'<') if self.s[self.at..].starts_with(b"<!--") => {
                    let end = self.s[self.at..].windows(3).position(|w| w == b"-->").ok_or("unterminated header")?;
                    self.at += end + 3;
                }
                _ => return Ok(()),
            }
        }
    }

    fn word(&mut self) -> String {
        let start = self.at;
        while self.peek().is_some_and(|c| !c.is_ascii_whitespace() && !b"=,{}[]\":".contains(&c)) {
            self.at += 1;
        }
        String::from_utf8_lossy(&self.s[start..self.at]).into_owned()
    }

    fn string(&mut self) -> R<String> {
        if self.s[self.at..].starts_with(b"\"\"\"") {
            self.at += 3;
            let end = self.s[self.at..].windows(3).position(|w| w == b"\"\"\"").ok_or("unterminated text")?;
            let t = String::from_utf8_lossy(&self.s[self.at..self.at + end]).into_owned();
            self.at += end + 3;
            return Ok(t);
        }
        self.at += 1;
        let mut out = Vec::new();
        loop {
            match self.peek().ok_or("unterminated string")? {
                b'"' => {
                    self.at += 1;
                    return Ok(String::from_utf8_lossy(&out).into_owned());
                }
                b'\\' => {
                    let c = *self.s.get(self.at + 1).ok_or("unterminated string")?;
                    out.push(match c {
                        b'n' => b'\n',
                        b't' => b'\t',
                        other => other,
                    });
                    self.at += 2;
                }
                c => {
                    out.push(c);
                    self.at += 1;
                }
            }
        }
    }

    fn value(&mut self, depth: usize) -> R<Text> {
        if depth > MAX_DEPTH {
            return Err("nested too deep");
        }
        self.skip()?;
        match self.peek().ok_or("value expected")? {
            b'{' => {
                self.at += 1;
                let mut m = Vec::new();
                loop {
                    self.skip()?;
                    match self.peek().ok_or("unterminated table")? {
                        b'}' => {
                            self.at += 1;
                            return Ok(Text::Object(m));
                        }
                        b'"' => {
                            let k = self.string()?;
                            m.push((k, self.after_key(depth)?));
                        }
                        _ => {
                            let k = self.word();
                            if k.is_empty() {
                                return Err("key expected");
                            }
                            m.push((k, self.after_key(depth)?));
                        }
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut a = Vec::new();
                loop {
                    self.skip()?;
                    if self.peek().ok_or("unterminated array")? == b']' {
                        self.at += 1;
                        return Ok(Text::Array(a));
                    }
                    a.push(self.value(depth + 1)?);
                }
            }
            b'"' => Ok(Text::Str(self.string()?)),
            b'#' if self.s.get(self.at + 1) == Some(&b'[') => {
                let end = self.s[self.at..].iter().position(|&c| c == b']').ok_or("unterminated blob")?;
                self.at += end + 1;
                Ok(Text::Other(String::new()))
            }
            _ => {
                let w = self.word();
                if w.is_empty() {
                    return Err("value expected");
                }
                // A flagged value such as `resource:"..."`.
                if self.peek() == Some(b':') {
                    self.at += 1;
                    return self.value(depth + 1);
                }
                Ok(Text::Other(w))
            }
        }
    }

    fn after_key(&mut self, depth: usize) -> R<Text> {
        self.skip()?;
        if self.peek() != Some(b'=') {
            return Err("'=' expected");
        }
        self.at += 1;
        self.value(depth + 1)
    }
}

/// Reads a KV3 text document; an empty text is an empty table.
pub(crate) fn parse(text: &str) -> R<Text> {
    let mut p = P { s: text.as_bytes(), at: 0 };
    p.skip()?;
    if p.peek().is_none() {
        return Ok(Text::Object(Vec::new()));
    }
    let v = p.value(0)?;
    p.skip()?;
    if p.peek().is_some() {
        return Err("text after the document");
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tables_arrays_strings_and_flags() {
        let t = parse(
            "<!-- kv3 encoding:text:version{x} format:vmdlkeys4:version{y} -->\n{\n\ta = [ 1.0, 2, ]\n\t// c\n\tb = { c = \"x\\\"y\" d = resource:\"p/q.vdata\" }\n\
             \t/* c */ \"e f\" = \"\"\"multi\nline\"\"\"\n\tg = #[ 00 01 ]\n\th = true\n}",
        )
        .unwrap();
        assert_eq!(t.get("a").unwrap().items().len(), 2);
        assert_eq!(t.get("b").and_then(|b| b.get("c")).and_then(Text::as_str), Some("x\"y"));
        assert_eq!(t.get("b").and_then(|b| b.get("d")).and_then(Text::as_str), Some("p/q.vdata"));
        assert_eq!(t.get("e f").and_then(Text::as_str), Some("multi\nline"));
        assert_eq!(t.get("h"), Some(&Text::Other("true".into())));
        assert_eq!(parse("").unwrap(), Text::Object(vec![]));
        for bad in ["{ a = }", "{ a = \"x }", "{ a 1 }", "{ } x", "[ 1"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let deep = "[".repeat(100);
        assert!(parse(&deep).is_err());
    }
}
