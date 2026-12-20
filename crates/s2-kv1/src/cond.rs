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
///
/// Any depth and length is read without recursion; the engine's own parser recurses and has no limit of its own.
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
    p.run()
}

// An expression being read: its value so far and how the next operand joins it.
struct Level {
    acc: bool,
    op: Option<u8>,
    not: bool,
}

impl Level {
    const fn new() -> Self {
        Level { acc: false, op: None, not: false }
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

    // Each `(` opens a level; a missing operand (`None` in the engine's tree) is false.
    fn run(&mut self) -> Option<bool> {
        let mut levels = vec![Level::new()];
        loop {
            // An operand.
            let mut v = if self.cur == b'(' {
                self.skip();
                levels.push(Level::new());
                continue;
            } else if let Some(leaf) = self.symbol() {
                self.advance();
                leaf.ok()?
            } else if self.cur == b'!' {
                false
            } else {
                return None;
            };
            loop {
                let top = levels.last_mut()?;
                if top.not {
                    v = !v;
                }
                // `!` drops the operand before it and applies to the next one.
                if self.cur == b'!' {
                    self.advance();
                    top.not = true;
                    break;
                }
                top.acc = match top.op {
                    None => v,
                    Some(b'&') => top.acc & v,
                    Some(_) => top.acc | v,
                };
                if self.cur == b'|' || self.cur == b'&' {
                    let op = self.cur;
                    let next = self.at(self.pos);
                    self.pos += 1;
                    if op & next != op {
                        return None;
                    }
                    self.advance();
                    *top = Level { acc: top.acc, op: Some(op), not: false };
                    break;
                }
                let done = levels.pop()?;
                if levels.is_empty() {
                    return Some(done.acc);
                }
                if self.cur != b')' {
                    return None;
                }
                self.advance();
                v = done.acc;
            }
        }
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
        if digits {
            // `V_atoi64` wraps; only the low 32 bits are tested.
            let n = name.iter().fold(0u32, |n, &d| n.wrapping_mul(10).wrapping_add(u32::from(d - b'0')));
            return Some(Ok(n != 0));
        }
        Some(Ok(self.symbols.value(&String::from_utf8_lossy(&name))))
    }
}
