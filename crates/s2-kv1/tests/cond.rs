//! Conditions as the engine's expression evaluator reads them.

use s2_kv1::{condition_holds, evaluate, Document, Options, Symbols};

fn check(expr: &str) -> Option<bool> {
    evaluate(expr, &Symbols::default())
}

#[test]
fn platform_symbols() {
    assert_eq!(check("$WIN32"), Some(true));
    assert_eq!(check("$windows"), Some(true));
    for s in ["$OSX", "$LINUX", "$posix", "$DEMO", "$X360", "$X360HIDEF", "$NOPE", "$WINXP", "$HIGHDPI"] {
        assert_eq!(check(s), Some(false), "{s}");
    }
    assert_eq!(evaluate("$HIGHDPI", &Symbols::default().with_high_dpi(true)), Some(true));
}

#[test]
fn language_symbols_follow_the_game_language() {
    assert_eq!(check("$ENGLISH"), Some(true));
    assert_eq!(check("$GERMAN"), Some(false));
    let german = Symbols::default().with_language("german");
    assert_eq!(evaluate("$german", &german), Some(true));
    assert_eq!(evaluate("$ENGLISH", &german), Some(false));
    // Only twelve names are languages; the rest are unknown symbols.
    assert_eq!(evaluate("$BRAZILIAN", &Symbols::default().with_language("brazilian")), Some(false));
}

#[test]
fn defined_symbols_and_numbers() {
    let s = Symbols::default().define("CVAR_sv_cheats", true).define("$MYFLAG", true);
    assert_eq!(evaluate("$cvar_sv_cheats", &s), Some(true));
    assert_eq!(evaluate("$myflag && !$OSX", &s), Some(true));
    assert_eq!(check("1"), Some(true));
    assert_eq!(check("0"), Some(false));
    assert_eq!(check("007"), Some(true));
}

#[test]
fn operators_bind_left_to_right_without_precedence() {
    assert_eq!(check("!$X360"), Some(true));
    // `!!X` reads as `!X`: the first `!` is the dropped operand of the second.
    assert_eq!(check("!!$WIN32"), Some(false));
    assert_eq!(check("$WIN32 && $OSX"), Some(false));
    assert_eq!(check("$WIN32 || $OSX"), Some(true));
    // (WIN32 || OSX) && OSX, not WIN32 || (OSX && OSX).
    assert_eq!(check("$WIN32 || $OSX && $OSX"), Some(false));
    assert_eq!(check("$OSX && ( $WIN32 || $OSX )"), Some(false));
    assert_eq!(check("($WIN32)"), Some(true));
    assert_eq!(check("$OSX&&!$WIN32||$WIN32"), Some(true));
    // A `!` after an operand applies to what follows; the operand before it is dropped.
    assert_eq!(check("$WIN32 !$WIN32"), Some(false));
}

#[test]
fn the_second_operator_char_only_needs_the_bits_of_the_first() {
    assert_eq!(check("$WIN32 &. $WIN32"), Some(true));
    assert_eq!(check("$WIN32 |} $OSX"), Some(true));
    assert_eq!(check("$WIN32 & $WIN32"), None);
    assert_eq!(check("$WIN32 | $OSX"), None);
}

#[test]
fn bad_expressions() {
    for bad in ["WIN32", "$WIN32 && ", "(", "($WIN32", "[$WIN32]", "$WIN32 && WIN32", "-1"] {
        assert_eq!(check(bad), None, "{bad:?}");
    }
    // Text after a complete expression is not read.
    assert_eq!(check("$WIN32 $OSX"), Some(true));
    assert_eq!(check("$WIN32)"), Some(true));
    assert_eq!(check(""), None);
    assert_eq!(check("  "), None);
    // A symbol of 128 characters or more is refused.
    assert_eq!(check(&format!("${}", "A".repeat(126))), Some(false));
    assert_eq!(check(&format!("${}", "A".repeat(127))), None);
}

#[test]
fn numbers_are_the_low_32_bits_of_a_wrapping_decimal() {
    // `V_atoi64(..)` then `test eax, eax`.
    assert_eq!(check("4294967296"), Some(false));
    assert_eq!(check("4294967297"), Some(true));
    assert_eq!(check("18446744073709551616"), Some(false));
    assert_eq!(check("18446744073709551617"), Some(true));
    assert_eq!(check(&"0".repeat(127)), Some(false));
    assert_eq!(check(&"0".repeat(128)), None);
}

#[test]
fn deep_and_long_expressions_do_not_exhaust_the_stack() {
    let n = 200_000;
    assert_eq!(check(&format!("{}$WIN32", "(".repeat(n))), None);
    assert_eq!(check(&format!("{}$WIN32{}", "(".repeat(n), ")".repeat(n))), Some(true));
    assert_eq!(check(&format!("{}$WIN32{}", "!(".repeat(n), ")".repeat(n))), Some(true));
    assert_eq!(check(&format!("{}$WIN32{}", "!(".repeat(n + 1), ")".repeat(n + 1))), Some(false));
    assert_eq!(check(&format!("{}$WIN32{}", "($OSX||".repeat(n), ")".repeat(n))), Some(true));
    assert_eq!(check(&format!("{}$WIN32", "$WIN32&&".repeat(500_000))), Some(true));
    assert_eq!(check(&format!("{}$OSX", "$WIN32&&".repeat(500_000))), Some(false));
    assert_eq!(check(&format!("$OSX{}", "||$OSX".repeat(500_000))), Some(false));
    assert_eq!(check(&format!("{}$WIN32", "!".repeat(500_000))), Some(false));
    assert_eq!(check(&format!("{}$WIN32 &&", "$WIN32&&".repeat(500_000))), None);
}

#[test]
fn condition_tokens_lose_their_brackets() {
    let s = Symbols::default();
    assert_eq!(condition_holds("[$WIN32]", &s), Some(true));
    assert_eq!(condition_holds("[!$WIN32]", &s), Some(false));
    assert_eq!(condition_holds("[$WIN32", &s), Some(true));
    assert_eq!(condition_holds("[]", &s), None);
}

#[test]
fn pairs_hold_by_their_last_condition() {
    let text =
        b"\"a\"\n{\n\t\"x\" \"1\" [$WIN32]\n\t\"y\" \"2\" [$OSX]\n\t\"z\" [$OSX] \"3\" [$WIN32]\n\t\"w\" [$OSX] { }\n\t\"v\" [bad] \"4\"\n\t\"u\" \"5\"\n}\n";
    let doc = Document::parse_with(text, Options::default().with_escapes(false)).unwrap();
    let s = Symbols::default();
    let block = doc.get(&["a"]).unwrap().block().unwrap();
    let held: Vec<_> = block.iter().filter(|p| p.holds(&s)).map(|p| p.key().into_owned()).collect();
    assert_eq!(held, ["x", "z", "u"]);
}

/// The engine's recursive parser and tree, step for step, for short inputs.
mod tree {
    use s2_kv1::Symbols;

    enum Node {
        Leaf(bool),
        Not(Tree),
        Op(u8, Tree, Tree),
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

    struct P<'a> {
        s: &'a [u8],
        cur: u8,
        pos: usize,
        sym: &'a Symbols,
    }

    pub fn evaluate(expr: &str, sym: &Symbols) -> Option<bool> {
        let mut p = P { s: expr.as_bytes(), cur: 0, pos: 0, sym };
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

    impl P<'_> {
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
            while self.cur == b'|' || self.cur == b'&' {
                let op = self.cur;
                let next = self.at(self.pos);
                self.pos += 1;
                if op & next != op {
                    return Err(());
                }
                self.advance();
                let right = self.unary()?;
                node = Some(Box::new(Node::Op(op, node, right)));
            }
            Ok(node)
        }
        fn unary(&mut self) -> Result<Tree, ()> {
            let mut node = self.primary()?;
            while self.cur == b'!' {
                self.advance();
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
            let first = self.cur;
            let digits = first.is_ascii_digit();
            if digits || first == b'$' {
                let mut name = vec![first];
                loop {
                    let c = self.at(self.pos);
                    let ok = if digits { c.is_ascii_digit() } else { c.is_ascii_alphanumeric() || c == b'_' };
                    if !ok || name.len() > 127 {
                        break;
                    }
                    name.push(c);
                    self.pos += 1;
                }
                if name.len() > 127 {
                    return Err(());
                }
                let v = if digits {
                    name.iter().fold(0u32, |n, &d| n.wrapping_mul(10).wrapping_add(u32::from(d - b'0'))) != 0
                } else {
                    self.sym.value(&String::from_utf8_lossy(&name))
                };
                self.advance();
                return Ok(Some(Box::new(Node::Leaf(v))));
            }
            if self.cur == b'!' {
                return Ok(None);
            }
            Err(())
        }
    }
}

#[test]
fn random_expressions_match_the_engine_tree() {
    const PARTS: &[&str] = &["$WIN32", "$OSX", "0", "1", "!", "(", ")", "&&", "||", "&", "|", " ", "\t", "&.", "|}", "x", "$", ""];
    let s = Symbols::default();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..200_000 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let mut r = seed;
        let len = (r % 12) as usize;
        let mut e = String::new();
        for _ in 0..len {
            r = r.rotate_left(5) ^ 0x2545_F491_4F6C_DD1D;
            e.push_str(PARTS[(r % PARTS.len() as u64) as usize]);
        }
        assert_eq!(evaluate(&e, &s), tree::evaluate(&e, &s), "{e:?}");
    }
}
