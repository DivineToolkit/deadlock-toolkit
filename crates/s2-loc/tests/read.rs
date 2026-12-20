//! What the engine's localizer takes from a file: one rule per test.

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use s2_loc::{Drop, Encoding, Error, Fatal, Fate, Issue, Layers, LocFile, Locfail, Options, Reject, Stop};

fn english() -> Options {
    Options::default()
}

fn german() -> Options {
    Options::default().with_language("german")
}

fn parse(text: &str) -> LocFile {
    LocFile::parse(text.as_bytes(), &english()).unwrap()
}

fn get(f: &LocFile, name: &str) -> Option<String> {
    f.get(name).map(|v| v.into_owned())
}

const BASIC: &str = "\"lang\"\r\n{\r\n\t\"Language\" \"English\"\r\n\t\"Tokens\"\r\n\t{\r\n\t\t\"a\" \"one\"\r\n\t\t\"B\" \"two\"\r\n\t}\r\n}\r\n";

#[test]
fn reads_the_tokens_block() {
    let f = parse(BASIC);
    assert_eq!(f.encoding(), Encoding::Utf8);
    assert_eq!(get(&f, "a").as_deref(), Some("one"));
    assert_eq!(get(&f, "b").as_deref(), Some("two"));
    assert_eq!(f.pairs().len(), 2);
    assert_eq!(f.stop(), Stop::Closed { line: 8 });
    assert!(f.issues().is_empty());
    assert!(!f.reports_failure());
}

#[test]
fn the_first_byte_must_be_a_quote_unless_there_is_a_bom() {
    for bad in ["", "\"", " \"lang\" {}", "// c\n\"lang\" {}", "\n\"lang\"{}", "\u{FEFF}"] {
        assert!(matches!(LocFile::parse(bad.as_bytes(), &english()), Err(Error::Rejected(Reject::Encoding))), "{bad:?}");
    }
    let bom = format!("\u{FEFF}// note\r\n{BASIC}");
    let f = LocFile::parse(bom.as_bytes(), &english()).unwrap();
    assert_eq!(f.encoding(), Encoding::Utf8Bom);
    assert_eq!(get(&f, "a").as_deref(), Some("one"));
    // EF without BB BF is neither a BOM nor a quote.
    assert!(LocFile::parse(b"\xEF\"lang\" { }", &english()).is_err());
}

#[test]
fn utf16_files_are_read_after_their_bom() {
    let mut bytes = vec![0xFF, 0xFE];
    for u in format!(" {BASIC}").replace("two", "deux \u{1F600}").encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let f = LocFile::parse(&bytes, &english()).unwrap();
    assert_eq!(f.encoding(), Encoding::Utf16Le);
    assert_eq!(get(&f, "b").as_deref(), Some("deux \u{1F600}"));
    // UTF-16 BE is not read.
    assert!(LocFile::parse(b"\xFE\xFF\0\"", &english()).is_err());
}

#[test]
fn the_root_name_is_free_and_tokens_may_sit_under_the_root() {
    let f = parse("\"whatever\" { \"x\" \"1\" \"y\" \"2\" }");
    assert_eq!(get(&f, "x").as_deref(), Some("1"));
    assert_eq!(get(&f, "y").as_deref(), Some("2"));
    // Pairs before the first `{` value are skipped.
    let f = parse("\"a\" \"b\" \"lang\" { \"Tokens\" { \"x\" \"1\" } }");
    assert_eq!(get(&f, "a"), None);
    assert_eq!(get(&f, "x").as_deref(), Some("1"));
    // After `Language`, other root pairs are ignored until `Tokens`.
    let f = parse("\"lang\" { \"Language\" \"x\" \"q\" \"1\" \"Tokens\" { \"x\" \"1\" } }");
    assert_eq!(get(&f, "q"), None);
    assert_eq!(get(&f, "x").as_deref(), Some("1"));
}

#[test]
fn the_first_close_in_the_tokens_ends_the_file() {
    let f = parse("\"lang\" { \"Tokens\" { \"x\" \"1\" } \"Tokens\" { \"y\" \"2\" } }");
    assert_eq!(get(&f, "y"), None);
    // A `Tokens` key inside the tokens is a token.
    let f = parse("\"lang\" { \"Tokens\" { \"Tokens\" \"{\" \"z\" \"3\" } }");
    assert_eq!(get(&f, "tokens").as_deref(), Some("{"));
    assert_eq!(get(&f, "z").as_deref(), Some("3"));
}

#[test]
fn a_bare_word_or_empty_key_ends_the_file() {
    let f = parse("\"lang\" { \"Tokens\" { \"x\" \"1\" y \"2\" \"z\" \"3\" } }");
    assert_eq!(get(&f, "x").as_deref(), Some("1"));
    assert_eq!(get(&f, "z"), None);
    assert_eq!(f.stop(), Stop::Bare { line: 1 });
    let f = parse("\"lang\" { \"Tokens\" { \"x\" unquoted \"z\" \"3\" } }");
    assert_eq!(get(&f, "x"), None);
    assert_eq!(f.stop(), Stop::Bare { line: 1 });
    let f = parse("\"lang\" { \"Tokens\" { \"\" \"1\" \"z\" \"3\" } }");
    assert_eq!(get(&f, "z"), None);
    assert_eq!(f.stop(), Stop::Bare { line: 1 });
    // An empty value is a value.
    let f = parse("\"lang\" { \"Tokens\" { \"x\" \"\" \"z\" \"3\" } }");
    assert_eq!(get(&f, "x").as_deref(), Some(""));
    assert_eq!(get(&f, "z").as_deref(), Some("3"));
    // `}` must be followed by whitespace or the end.
    let f = parse("\"lang\" { \"Tokens\" { \"x\" \"1\" }}");
    assert_eq!(f.stop(), Stop::Bare { line: 1 });
}

#[test]
fn comments_only_where_a_key_starts() {
    let f = parse("\"lang\" { \"Tokens\" { // \"x\" \"1\"\n \"y\" \"2\" } }");
    assert_eq!(get(&f, "x"), None);
    assert_eq!(get(&f, "y").as_deref(), Some("2"));
    // After a key, `//` is the value.
    let f = parse("\"lang\" { \"Tokens\" { \"y\" //\"2\"\n } }");
    assert_eq!(get(&f, "y").as_deref(), Some("//"));
    // A comment ends at a carriage return too.
    let f = parse("\"lang\" { \"Tokens\" { // c\r\"y\" \"2\" } }");
    assert_eq!(get(&f, "y").as_deref(), Some("2"));
}

#[test]
fn three_escapes_and_literal_backslashes() {
    let f = parse(r#""lang" { "Tokens" { "x" "a\nb\"c\\d\te\r\q\" } }"#);
    assert_eq!(get(&f, "x").as_deref(), Some("a\nb\"c\\d\\te\\r\\q\" } }"));
    let f = parse("\"lang\" { \"Tokens\" { \"x\" \"two\nlines\" \"y\" \"1\" } }");
    assert_eq!(get(&f, "x").as_deref(), Some("two\nlines"));
    assert_eq!(f.pairs()[1].line(), 2);
}

#[test]
fn names_are_case_insensitive_and_the_last_value_wins() {
    let f = parse("\"lang\" { \"Tokens\" { \"Hero_X\" \"1\" \"hero_x\" \"2\" \"HERO_X\" \"2\" } }");
    assert_eq!(get(&f, "hero_X").as_deref(), Some("2"));
    // The last pair that sets it decides, so that is the one to edit.
    assert_eq!(f.winner("HERO_x"), Some(2));
    assert_eq!(f.pairs()[0].fate(), Fate::Stored);
    assert_eq!(f.pairs()[1].fate(), Fate::Overwrote { earlier: 0 });
    assert_eq!(f.pairs()[2].fate(), Fate::Same);
    // The name keeps the case of its first pair.
    assert_eq!(f.tokens().next().map(|t| t.name.into_owned()).as_deref(), Some("Hero_X"));
}

#[test]
fn duplicates_fail_when_the_game_says_so() {
    let o = Options::default().with_duplicate_tokens_fail(true);
    let f = LocFile::parse(b"\"lang\" { \"Tokens\" { \"x\" \"1\" \"x\" \"2\" } }", &o).unwrap();
    assert_eq!(get(&f, "x").as_deref(), Some("1"));
    assert_eq!(f.winner("x"), Some(0));
    assert_eq!(f.pairs()[1].fate(), Fate::Dropped(Drop::Duplicate));
    assert!(f.reports_failure());
}

#[test]
fn gender_and_plural_suffixes() {
    let f = parse("\"lang\" { \"Tokens\" { \"hero_a:n\" \"A\" \"b:f\" \"B\" \"c:nf\" \"C\" \"d:help\" \"D\" \"e:nl\" \"E\" \"g:n{x}\" \"G\" } }");
    assert_eq!(get(&f, "hero_a").as_deref(), Some("A"));
    assert_eq!(get(&f, "hero_a:n"), None);
    assert_eq!(f.pairs()[0].name(), "hero_a");
    assert!(f.pairs()[0].flags().n);
    assert_eq!(get(&f, "b:f").as_deref(), Some("B"));
    assert_eq!(get(&f, "c:f").as_deref(), Some("C"));
    assert_eq!(get(&f, "d:help").as_deref(), Some("D"));
    assert_eq!(get(&f, "e").as_deref(), Some("E"));
    // `{x}` is a context, fatal in English.
    assert_eq!(f.fatal().map(|i| i.issue), Some(Issue::Fatal(Fatal::Context)));
    assert_eq!(f.stop(), Stop::Fatal { line: 1 });
    let f = LocFile::parse(b"\"lang\" { \"Tokens\" { \"g:n{x}\" \"G\" } }", &german()).unwrap();
    assert_eq!(get(&f, "g").as_deref(), Some("G"));
}

#[test]
fn a_bad_suffix_letter_is_fatal_in_any_language() {
    for name in ["x:N", "x:q", "x:", "a:b:nq"] {
        let text = format!("\"lang\" {{ \"Tokens\" {{ \"ok\" \"1\" \"{name}\" \"v\" \"after\" \"2\" }} }}");
        for o in [english(), german()] {
            let f = LocFile::parse(text.as_bytes(), &o).unwrap();
            if name == "x:" {
                assert!(f.fatal().is_none(), "{name}");
                assert_eq!(f.get("x:").as_deref(), Some("v"));
                continue;
            }
            assert!(matches!(f.fatal().map(|i| i.issue), Some(Issue::Fatal(Fatal::UsageChar(_)))), "{name}");
            assert_eq!(get(&f, "ok").as_deref(), Some("1"));
            assert_eq!(get(&f, "after"), None);
        }
    }
    let f = parse("\"lang\" { \"Tokens\" { \"x:g\" \"1\" } }");
    assert_eq!(f.fatal().map(|i| i.issue), Some(Issue::Fatal(Fatal::G)));
    let f = LocFile::parse(b"\"lang\" { \"Tokens\" { \"x:gp\" \"1\" } }", &german()).unwrap();
    assert!(f.fatal().is_none());
    assert_eq!(get(&f, "x:gp").as_deref(), Some("1"));
}

#[test]
fn pairs_the_engine_refuses() {
    let f = parse("\"lang\" { \"Tokens\" { \"#x\" \"1\" \"y:l\" \"2\" \"z\" \"3\" } }");
    assert_eq!(f.pairs()[0].fate(), Fate::Dropped(Drop::Hash));
    assert_eq!(f.pairs()[1].fate(), Fate::Dropped(Drop::PluralWithoutGender));
    assert_eq!(get(&f, "y"), None);
    assert_eq!(get(&f, "z").as_deref(), Some("3"));
    assert!(f.reports_failure());
}

#[test]
fn english_only_pairs_in_other_languages() {
    let text = b"\"lang\" { \"Tokens\" { \"[english]x\" \"1\" \"y\" \"2\" } }";
    let f = LocFile::parse(text, &english()).unwrap();
    assert_eq!(get(&f, "[english]x").as_deref(), Some("1"));
    let f = LocFile::parse(text, &german()).unwrap();
    assert_eq!(f.pairs()[0].fate(), Fate::Dropped(Drop::EnglishOnly));
    assert_eq!(get(&f, "y").as_deref(), Some("2"));
}

#[test]
fn conditions_after_the_value() {
    let f = parse("\"lang\" { \"Tokens\" { \"a\" \"1\" [$WIN32] \"b\" \"2\" [!$WIN32] \"c\" \"3\" [$X360] \"d\" \"4\" [$WIN32&x] \"e\" \"5\" } }");
    assert_eq!(get(&f, "a").as_deref(), Some("1"));
    assert_eq!(f.pairs()[0].condition(), Some("[$WIN32]"));
    assert_eq!(get(&f, "b"), None);
    assert_eq!(f.pairs()[1].fate(), Fate::Dropped(Drop::Condition));
    assert_eq!(get(&f, "c"), None);
    // A condition that does not parse keeps the pair.
    assert_eq!(get(&f, "d").as_deref(), Some("4"));
    assert_eq!(get(&f, "e").as_deref(), Some("5"));
    // A condition ends at whitespace; what follows is read as the next key.
    let f = parse("\"lang\" { \"Tokens\" { \"a\" \"1\" [$X360 || $WIN32] \"b\" \"2\" } }");
    assert_eq!(get(&f, "a"), None);
    assert_eq!(get(&f, "b"), None);
    assert_eq!(f.stop(), Stop::Bare { line: 1 });
    // A quoted `[...]` after a value is the next key.
    let f = parse("\"lang\" { \"Tokens\" { \"a\" \"1\" \"[x]\" \"2\" } }");
    assert_eq!(get(&f, "[x]").as_deref(), Some("2"));
    // A condition between key and value is a bare value.
    let f = parse("\"lang\" { \"Tokens\" { \"a\" [$WIN32] \"1\" } }");
    assert_eq!(get(&f, "a"), None);
    assert_eq!(f.stop(), Stop::Bare { line: 1 });
}

#[test]
fn long_keys_values_and_conditions_are_cut() {
    let key = "k".repeat(200);
    let f = parse(&format!("\"lang\" {{ \"Tokens\" {{ \"{key}\" \"v\" }} }}"));
    assert_eq!(get(&f, &key[..127]).as_deref(), Some("v"));
    assert_eq!(f.issues()[0].issue, Issue::KeyCut);
    // A cut never splits a character.
    let key = format!("{}é", "k".repeat(126));
    let f = parse(&format!("\"lang\" {{ \"Tokens\" {{ \"{key}\" \"v\" }} }}"));
    assert_eq!(get(&f, &key[..126]).as_deref(), Some("v"));
    let value = "v".repeat(30000);
    let f = parse(&format!("\"lang\" {{ \"Tokens\" {{ \"k\" \"{value}\" }} }}"));
    assert_eq!(get(&f, "k").map(|v| v.len()), Some(24575));
}

#[test]
fn values_with_variants_are_checked() {
    // Plain names need no gender in English.
    let f = parse("\"lang\" { \"Tokens\" { \"hero_x:n\" \"X\" } }");
    assert!(!f.reports_failure());
    // German has genders: a `:n` token without one fails the file, but keeps the value.
    let f = LocFile::parse(b"\"lang\" { \"Tokens\" { \"hero_x:n\" \"X\" } }", &german()).unwrap();
    assert!(f.reports_failure());
    assert_eq!(f.issues()[0].issue, Issue::Locfail(Locfail::NoGender));
    assert_eq!(get(&f, "hero_x").as_deref(), Some("X"));
    let f = LocFile::parse("\"lang\" { \"Tokens\" { \"hero_x:n\" \"#|m|#Abrams\" } }".as_bytes(), &german()).unwrap();
    assert!(!f.reports_failure(), "{:?}", f.issues());
    assert_eq!(get(&f, "hero_x").as_deref(), Some("#|m|#Abrams"));
    // Czech writes `ma`, a code the reader knows.
    let f = LocFile::parse("\"lang\" { \"Tokens\" { \"hero_x:n\" \"#|ma|#X\" } }".as_bytes(), &Options::default().with_language("czech")).unwrap();
    assert!(!f.reports_failure(), "{:?}", f.issues());
    let f = LocFile::parse(b"\"lang\" { \"Tokens\" { \"hero_x:n\" \"#|q|#X\" } }", &german()).unwrap();
    assert_eq!(f.issues()[0].issue, Issue::Locfail(Locfail::VariantNoGender));
    // `c` is not a German gender.
    let f = LocFile::parse(b"\"lang\" { \"Tokens\" { \"hero_x:n\" \"#|c|#X\" } }", &german()).unwrap();
    assert_eq!(f.issues()[0].issue, Issue::Locfail(Locfail::BadGender));
    // Variants need `:n`.
    let f = LocFile::parse(b"\"lang\" { \"Tokens\" { \"hero_x\" \"#|m|#X\" } }", &german()).unwrap();
    assert!(f.issues().iter().any(|i| i.issue == Issue::Locfail(Locfail::VariantsWithoutGender)));
    // A plural count needs `:l`.
    let f = LocFile::parse(b"\"lang\" { \"Tokens\" { \"x:n\" \"#|m,1|#X\" } }", &german()).unwrap();
    assert!(f.issues().iter().any(|i| i.issue == Issue::Locfail(Locfail::PluralWithoutL)));
    // Every variant has the same gender.
    let f = LocFile::parse(b"\"lang\" { \"Tokens\" { \"x:n\" \"#|m|#A#|f|#B\" } }", &german()).unwrap();
    assert!(f.issues().iter().any(|i| i.issue == Issue::Locfail(Locfail::MixedGenders)));
    // English variants: one part, and some flag.
    let f = parse("\"lang\" { \"Tokens\" { \"x\" \"#|m|#A#|m|#B\" } }");
    assert!(f.issues().iter().any(|i| i.issue == Issue::Locfail(Locfail::Parts)));
    assert!(f.issues().iter().any(|i| i.issue == Issue::Locfail(Locfail::NoFlags)));
}

#[test]
fn a_nul_ends_the_file() {
    let f = LocFile::parse(b"\"lang\" { \"Tokens\" { \"x\" \"1\" \0 \"y\" \"2\" } }", &english()).unwrap();
    assert_eq!(get(&f, "x").as_deref(), Some("1"));
    assert_eq!(get(&f, "y"), None);
    assert_eq!(f.stop(), Stop::End);
}

#[test]
fn the_language_of_a_file_name() {
    assert_eq!(s2_loc::language_of("citadel_main_english.txt"), Some("english"));
    assert_eq!(s2_loc::language_of("resource/citadel_gc_hero_names_schinese.txt"), Some("schinese"));
    assert_eq!(s2_loc::language_of("notes.txt"), None);
}

#[test]
fn an_unknown_language_still_reads_suffixes() {
    // The add skips suffixes only for a file without a name; the language does not matter.
    let x = Options::default().with_language("klingon");
    let f = LocFile::parse(b"\"lang\" { \"Tokens\" { \"hero_a:n\" \"A\" \"x:gp\" \"1\" \"[english]y\" \"2\" \"z:q\" \"3\" } }", &x).unwrap();
    assert_eq!(get(&f, "hero_a").as_deref(), Some("A"));
    assert_eq!(get(&f, "x:gp").as_deref(), Some("1"));
    assert_eq!(f.pairs()[2].fate(), Fate::Dropped(Drop::EnglishOnly));
    assert_eq!(f.fatal().map(|i| i.issue), Some(Issue::Fatal(Fatal::UsageChar('q'))));
}

#[test]
fn the_same_value_again_keeps_the_first_pair_when_duplicates_fail() {
    let text = b"\"lang\" { \"Tokens\" { \"x\" \"1\" \"x\" \"1\" } }";
    let f = LocFile::parse(text, &Options::default().with_duplicate_tokens_fail(true)).unwrap();
    assert_eq!(f.pairs()[1].fate(), Fate::Same);
    // Editing the second pair would be refused as a duplicate, so the first one decides.
    assert_eq!(f.winner("x"), Some(0));
    assert_eq!(parse(std::str::from_utf8(text).unwrap()).winner("x"), Some(1));
}

#[test]
fn values_compare_with_case() {
    let f = parse("\"lang\" { \"Tokens\" { \"x\" \"Abc\" \"x\" \"abc\" } }");
    assert_eq!(f.pairs()[1].fate(), Fate::Overwrote { earlier: 0 });
    assert_eq!(get(&f, "x").as_deref(), Some("abc"));
}

#[test]
fn vertical_tab_and_form_feed_are_whitespace() {
    let f = parse("\"lang\"\x0b{\x0c\"Tokens\"\x0b\x0c{\x0b\"a\"\x0c\"1\"\x0b}\x0c}");
    assert_eq!(get(&f, "a").as_deref(), Some("1"));
    assert_eq!(f.stop(), Stop::Closed { line: 1 });
}

#[test]
fn the_language_key_ignores_case() {
    // A `LANGUAGE` pair still counts as the language, so a later root pair is not the first token.
    let f = parse("\"lang\" { \"LANGUAGE\" \"English\" \"q\" \"1\" \"Tokens\" { \"x\" \"2\" } }");
    assert_eq!(get(&f, "q"), None);
    assert_eq!(get(&f, "x").as_deref(), Some("2"));
}

#[test]
fn tokens_carry_the_flags_of_their_first_pair() {
    let f = parse("\"lang\" { \"Tokens\" { \"hero_a:n\" \"A\" \"Hero_A\" \"B\" \"b:f\" \"C\" } }");
    let t: Vec<_> = f.tokens().map(|t| (t.name.into_owned(), t.flags.n, t.flags.f, t.value.into_owned())).collect();
    assert_eq!(t, [("hero_a".into(), true, false, "B".into()), ("b:f".into(), false, true, "C".into())]);
}

#[test]
fn the_language_file_layers_over_the_english_one() {
    let en = parse("\"lang\" { \"Tokens\" { \"a\" \"A\" \"b\" \"B\" \"c:n\" \"C\" } }");
    let de = LocFile::parse(b"\"lang\" { \"Tokens\" { \"B\" \"Bde\" \"d\" \"D\" \"#a\" \"no\" \"c:n\" \"#|f|#Cde\" [$OSX] } }", &german()).unwrap();
    let both = Layers::new([&en, &de]);
    assert_eq!(both.get("a").as_deref(), Some("A"));
    assert_eq!(both.get("b").as_deref(), Some("Bde"));
    assert_eq!(both.get("c").as_deref(), Some("C"));
    assert_eq!(both.get("d").as_deref(), Some("D"));
    assert_eq!(both.get("e"), None);
    assert_eq!(both.source("b"), Some(1));
    assert_eq!(both.source("a"), Some(0));
    let names: Vec<_> = both.tokens().map(|t| (t.name.into_owned(), t.value.into_owned())).collect();
    assert_eq!(names, [("a".into(), "A".into()), ("b".into(), "Bde".into()), ("c".into(), "C".into()), ("d".into(), "D".into())]);
}

#[test]
fn layers_keep_a_name_that_is_not_utf8() {
    let mut bytes = b"\"lang\" { \"Tokens\" { \"a".to_vec();
    bytes.extend_from_slice(&[0xFF]);
    bytes.extend_from_slice(b"\" \"v\" } }");
    let f = LocFile::parse(&bytes, &Options::default()).unwrap();
    let layers = Layers::new([&f]);
    let all: Vec<_> = layers.tokens().collect();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].value, "v");
}
