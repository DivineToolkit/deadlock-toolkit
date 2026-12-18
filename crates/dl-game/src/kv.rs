//! Valve KeyValues text (`libraryfolders.vdf`, `appmanifest_*.acf`): just enough to read them.

/// A value: text, or a block of key/value pairs in file order.
#[derive(Debug, Clone, PartialEq)]
pub enum Kv {
    Str(String),
    Block(Vec<(String, Kv)>),
}

impl Kv {
    /// First value under `key`, ignoring case like the engine does.
    pub fn get(&self, key: &str) -> Option<&Kv> {
        match self {
            Kv::Block(pairs) => pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v),
            Kv::Str(_) => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Kv::Str(s) => Some(s),
            Kv::Block(_) => None,
        }
    }

    pub fn pairs(&self) -> &[(String, Kv)] {
        match self {
            Kv::Block(pairs) => pairs,
            Kv::Str(_) => &[],
        }
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Text(String),
    Open,
    Close,
}

fn tokens(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => out.push(Token::Open),
            '}' => out.push(Token::Close),
            '"' => {
                let mut s = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(other) => s.push(other),
                            None => break,
                        },
                        _ => s.push(c),
                    }
                }
                out.push(Token::Text(s));
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            // Conditionals such as `[$WIN32]` are skipped.
            '[' => {
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {}
            c => {
                let mut s = String::from(c);
                while let Some(&n) = chars.peek() {
                    if n.is_whitespace() || n == '{' || n == '}' || n == '"' {
                        break;
                    }
                    s.push(n);
                    chars.next();
                }
                out.push(Token::Text(s));
            }
        }
    }
    out
}

/// Parse a file into one block holding its top-level pairs. Unbalanced input keeps what was read.
pub fn parse(text: &str) -> Kv {
    let toks = tokens(text);
    let mut pos = 0;
    Kv::Block(block(&toks, &mut pos))
}

fn block(toks: &[Token], pos: &mut usize) -> Vec<(String, Kv)> {
    let mut pairs = Vec::new();
    while let Some(t) = toks.get(*pos) {
        *pos += 1;
        let Token::Text(key) = t else { break };
        match toks.get(*pos) {
            Some(Token::Text(v)) => {
                *pos += 1;
                pairs.push((key.clone(), Kv::Str(v.clone())));
            }
            Some(Token::Open) => {
                *pos += 1;
                pairs.push((key.clone(), Kv::Block(block(toks, pos))));
            }
            Some(Token::Close) | None => break,
        }
    }
    pairs
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nested_blocks_and_escapes() {
        let kv = parse("\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t\t\"apps\" { \"1422450\" \"39368005050\" }\n\t}\n}\n");
        let lib = kv.get("libraryfolders").and_then(|l| l.get("0")).unwrap();
        assert_eq!(lib.get("path").and_then(Kv::as_str), Some("C:\\Program Files (x86)\\Steam"));
        assert_eq!(lib.get("apps").and_then(|a| a.get("1422450")).and_then(Kv::as_str), Some("39368005050"));
    }

    #[test]
    fn skips_comments_and_conditionals_and_ignores_key_case() {
        let kv = parse("// header\n\"AppState\" { \"buildid\" \"27334807\" [$WIN32] unquoted value }");
        let app = kv.get("appstate").unwrap();
        assert_eq!(app.get("BuildID").and_then(Kv::as_str), Some("27334807"));
        assert_eq!(app.get("unquoted").and_then(Kv::as_str), Some("value"));
    }

    #[test]
    fn unbalanced_input_keeps_what_was_read() {
        let kv = parse("\"a\" { \"b\" \"1\"");
        assert_eq!(kv.get("a").and_then(|a| a.get("b")).and_then(Kv::as_str), Some("1"));
        assert_eq!(parse("").pairs().len(), 0);
    }
}
