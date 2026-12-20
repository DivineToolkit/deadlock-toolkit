//! Conditions such as `[$WIN32]` and `[!$X360 && $WINDOWS]`, evaluated as the engine's expression evaluator does.
//!
//! Operands are `$NAME` symbols or decimal numbers. `&&` and `||` bind left to right with no precedence, `!` applies
//! to the operand after it, parentheses group. Text after a complete expression is ignored.

/// What the symbols of a condition mean on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Symbols {
    /// The game language (`cl_language`), for `$ENGLISH`, `$GERMAN` and the other ten language symbols.
    pub language: String,
    /// `$HIGHDPI`.
    pub high_dpi: bool,
    /// `$WINXP`: the engine asks the OS; false on any Windows it runs on today.
    pub win_xp: bool,
    defined: Vec<(String, bool)>,
}

impl Default for Symbols {
    fn default() -> Self {
        Symbols { language: "english".into(), high_dpi: false, win_xp: false, defined: Vec::new() }
    }
}

// Built in before any defined symbol.
const FIXED: &[(&str, Option<bool>)] = &[
    ("WIN32", Some(true)),
    ("WINDOWS", Some(true)),
    ("OSX", Some(false)),
    ("LINUX", Some(false)),
    ("POSIX", Some(false)),
    ("WINXP", None),
    ("DEMO", Some(false)),
    ("HIGHDPI", None),
];
const CONSOLE: &[&str] = &["X360HIDEF", "X360LODEF", "X360WIDE", "X360SPLITSCREEN", "X360GUEST"];
const LANGUAGES: &[&str] =
    &["ENGLISH", "JAPANESE", "GERMAN", "FRENCH", "SPANISH", "ITALIAN", "KOREAN", "TCHINESE", "PORTUGUESE", "SCHINESE", "POLISH", "RUSSIAN"];

impl Symbols {
    #[must_use]
    pub fn with_language(mut self, language: &str) -> Self {
        language.clone_into(&mut self.language);
        self
    }

    #[must_use]
    pub fn with_high_dpi(mut self, high_dpi: bool) -> Self {
        self.high_dpi = high_dpi;
        self
    }

    #[must_use]
    pub fn with_win_xp(mut self, win_xp: bool) -> Self {
        self.win_xp = win_xp;
        self
    }

    /// Sets a symbol the game registers or a console variable (`CVAR_name`); case is ignored, a leading `$` too.
    #[must_use]
    pub fn define(mut self, name: &str, value: bool) -> Self {
        let name = name.strip_prefix('$').unwrap_or(name);
        self.defined.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        self.defined.push((name.to_owned(), value));
        self
    }

    /// The value of a symbol, `$` optional. Unknown symbols are false.
    pub fn value(&self, symbol: &str) -> bool {
        let s = symbol.strip_prefix('$').unwrap_or(symbol);
        if let Some((name, v)) = FIXED.iter().find(|(n, _)| n.eq_ignore_ascii_case(s)) {
            return v.unwrap_or(match *name {
                "WINXP" => self.win_xp,
                _ => self.high_dpi,
            });
        }
        if let Some((_, v)) = self.defined.iter().find(|(n, _)| n.eq_ignore_ascii_case(s)) {
            return *v;
        }
        if CONSOLE.iter().any(|n| n.eq_ignore_ascii_case(s)) {
            return false;
        }
        if LANGUAGES.iter().any(|n| n.eq_ignore_ascii_case(s)) {
            let lang = if self.language.is_empty() { "english" } else { &self.language };
            return s.eq_ignore_ascii_case(lang);
        }
        false
    }
}

/// A condition token as written, `[...]`: the brackets go, then the text is evaluated. `None` when it does not parse.
pub fn condition_holds(raw: &str, symbols: &Symbols) -> Option<bool> {
    let inner = raw.strip_prefix('[').map_or(raw, |r| r.strip_suffix(']').unwrap_or(r));
    evaluate(inner, symbols)
}

/// The value of an expression, `None` when it does not parse (an empty one does not).
pub fn evaluate(expr: &str, symbols: &Symbols) -> Option<bool> {
    let mut p = Expr { s: expr.as_bytes(), cur: 0, pos: 0, symbols };
    p.cur = p.at(0);
    if p.cur != 0 {
        let mut i = 0;
        while matches!(p.at(i), b' ' | b'\t') {
            i += 1;
        }
        p.cur = p.at(i);
        p.pos = i + 1;
    }
    p.expr().ok().map(|n| value(n.as_deref()))
}

enum Node {
    Leaf(bool),
    Not(Option<Box<Node>>),
    Op(u8, Option<Box<Node>>, Option<Box<Node>>),
}

type Tree = Option<Box<Node>>;

fn value(n: Option<&Node>) -> bool {
    match n {
        None => false,
        Some(Node::Leaf(b)) => *b,
        Some(Node::Not(r)) => !value(r.as_deref()),
        Some(Node::Op(b'&', l, r)) => value(l.as_deref()) & value(r.as_deref()),
        Some(Node::Op(_, l, r)) => value(l.as_deref()) | value(r.as_deref()),
    }
}

// Symbols are buffered in 128 bytes.
const MAX_SYMBOL: usize = 127;

struct Expr<'a> {
    s: &'a [u8],
    cur: u8,
    pos: usize,
    symbols: &'a Symbols,
}

impl Expr<'_> {
    fn at(&self, i: usize) -> u8 {
        self.s.get(i).copied().unwrap_or(0)
    }

    fn skip(&mut self) {
        while matches!(self.at(self.pos), b' ' | b'\t') {
            self.pos += 1;
        }
        self.cur = self.at(self.pos);
        self.pos += 1;
    }

    fn advance(&mut self) {
        if self.cur != 0 {
            self.skip();
        }
    }

    fn expr(&mut self) -> Result<Tree, ()> {
        let mut node = self.unary()?;
        loop {
            if self.cur != b'|' && self.cur != b'&' {
                return Ok(node);
            }
            let op = self.cur;
            let next = self.at(self.pos);
            self.pos += 1;
            if op & next != op {
                return Err(());
            }
            self.advance();
            let mut right = self.primary()?;
            while self.cur == b'!' {
                self.advance();
                let _dropped = right;
                right = Some(Box::new(Node::Not(self.primary()?)));
            }
            node = Some(Box::new(Node::Op(op, node, right)));
        }
    }

    fn unary(&mut self) -> Result<Tree, ()> {
        let mut node = self.primary()?;
        while self.cur == b'!' {
            self.advance();
            let _dropped = node;
            node = Some(Box::new(Node::Not(self.primary()?)));
        }
        Ok(node)
    }

    fn primary(&mut self) -> Result<Tree, ()> {
        if self.cur == b'(' {
            self.skip();
            let node = self.expr()?;
            if self.cur != b')' {
                return Err(());
            }
            self.advance();
            return Ok(node);
        }
        if let Some(leaf) = self.symbol() {
            self.advance();
            return Ok(Some(Box::new(Node::Leaf(leaf?))));
        }
        if self.cur == b'!' {
            return Ok(None);
        }
        Err(())
    }

    /// A number or a `$` symbol starting at the current char: its value, an error when too long, `None` if neither.
    fn symbol(&mut self) -> Option<Result<bool, ()>> {
        let first = self.cur;
        let digits = first.is_ascii_digit();
        if !digits && first != b'$' {
            return None;
        }
        let mut name = vec![first];
        loop {
            let c = self.at(self.pos);
            let ok = if digits { c.is_ascii_digit() } else { c.is_ascii_alphanumeric() || c == b'_' };
            if !ok || name.len() > MAX_SYMBOL {
                break;
            }
            name.push(c);
            self.pos += 1;
        }
        if name.len() > MAX_SYMBOL {
            return Some(Err(()));
        }
        Some(Ok(if digits { name.iter().any(|&d| d != b'0') } else { self.symbols.value(&String::from_utf8_lossy(&name)) }))
    }
}
