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
