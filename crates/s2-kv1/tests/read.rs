//! Parsing keeps every byte; the read API sees keys, text, duplicates and conditions as the engine does.

use s2_kv1::{Document, Encoding, Error, Options, Value};

const LOC: &str = "\u{feff}\"lang\"\r\n{\r\n\t\"Language\" \"English\"\r\n\t\"Tokens\"\r\n\t{\r\n\t\t// names\r\n\t\t\"hero_hornet:n\" \"Vindicta\"\r\n\t\t\"hero_hornet_sort:n\"\t\"Vindicta\" // \"x\"\r\n\t\t\"hero_bull:n\" \"Abrams\"\r\n\t\t\"Quote\" \"say \\\"hi\\\"\\n\"\r\n\t}\r\n}\r\n";

const GI: &str = "\"GameInfo\"\n{\n\tgame \t\t\"citadel\"\n\tFileSystem\n\t{\n\t\tSearchPaths\n\t\t{\n\t\t\tGame_LowViolence\tcitadel_lv\n\t\t\tGame\t\t\t\tcitadel/addons // mods\n\t\t\tGame\t\t\t\tcitadel\n\t\t\tGame\t\t\t\tcore\n\t\t}\n\t}\n}\n";

const SCHEME: &str = "Scheme\r\n{\r\n\tFonts\r\n\t{\r\n\t\tDefault\r\n\t\t{\r\n\t\t\t\"1\"\t[$WIN32]\r\n\t\t\t{\r\n\t\t\t\t\"tall\"\t\"32\"\t[$WIN32]\r\n\t\t\t\t\"name\" = \"Verdana\"\r\n\t\t\t}\r\n\t\t}\r\n\t}\r\n}";

fn utf16(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

#[test]
fn every_fixture_writes_back_byte_for_byte() {
    for text in [LOC, GI, SCHEME, "", "\r\n", "// only a comment", "a{}", "\"k\" { \"x\" \"1\" \"x\" \"2\" }"] {
        let doc = Document::parse(text.as_bytes()).unwrap();
        assert_eq!(doc.to_bytes(), text.as_bytes(), "{text:?}");
    }
    let wide = utf16(GI);
    let doc = Document::parse(&wide).unwrap();
    assert_eq!(doc.encoding(), Encoding::Utf16Le);
    assert_eq!(doc.to_bytes(), wide);
}

#[test]
fn bytes_that_are_not_utf8_are_kept() {
    let text = b"\"k\" { \"name\" \"caf\xE9\" }\n";
    let doc = Document::parse(text).unwrap();
    assert_eq!(doc.encoding(), Encoding::Utf8);
    assert_eq!(doc.to_bytes(), text);
    assert_eq!(doc.text(&["k", "name"]).unwrap(), "caf\u{FFFD}");
}

#[test]
fn encodings_are_told_by_their_mark() {
    assert_eq!(Document::parse(LOC.as_bytes()).unwrap().encoding(), Encoding::Utf8Bom);
    assert_eq!(Document::parse(GI.as_bytes()).unwrap().encoding(), Encoding::Utf8);
    assert_eq!(Document::parse(&utf16(LOC.trim_start_matches('\u{feff}'))).unwrap().encoding(), Encoding::Utf16Le);
}

#[test]
fn paths_ignore_ascii_case_and_text_is_unescaped() {
    let doc = Document::parse(LOC.as_bytes()).unwrap();
    assert_eq!(doc.text(&["LANG", "tokens", "HERO_BULL:N"]).unwrap(), "Abrams");
    assert_eq!(doc.text(&["lang", "Tokens", "Quote"]).unwrap(), "say \"hi\"\n");
    assert_eq!(doc.get(&["lang", "Tokens", "Quote"]).unwrap().key_token().raw(), b"\"Quote\"");
    assert!(doc.text(&["lang", "Tokens"]).is_none());
    assert!(doc.get(&["lang", "nothing"]).is_none());
    assert!(doc.get(&[]).is_none());
    let tokens = doc.get(&["lang", "Tokens"]).unwrap().block().unwrap();
    let keys: Vec<_> = tokens.iter().map(|p| p.key().into_owned()).collect();
    assert_eq!(keys, ["hero_hornet:n", "hero_hornet_sort:n", "hero_bull:n", "Quote"]);
}

#[test]
fn duplicate_keys_are_all_kept_in_order() {
    let doc = Document::parse(GI.as_bytes()).unwrap();
    let paths = doc.get(&["GameInfo", "FileSystem", "SearchPaths"]).unwrap().block().unwrap();
    assert_eq!(paths.len(), 4);
    let games: Vec<_> = paths.get_all("game").map(|p| p.text().unwrap().into_owned()).collect();
    assert_eq!(games, ["citadel/addons", "citadel", "core"]);
    assert_eq!(paths.text("GAME").unwrap(), "citadel/addons");
    assert_eq!(paths.position("game"), Some(1));
    assert!(!paths.pairs()[0].key_token().is_quoted());
}

#[test]
fn conditions_and_equals_signs_read_like_the_engine() {
    let doc = Document::parse(SCHEME.as_bytes()).unwrap();
    let one = doc.get(&["Scheme", "Fonts", "Default", "1"]).unwrap();
    assert_eq!(one.condition().unwrap(), "[$WIN32]");
    let tall = doc.get(&["Scheme", "Fonts", "Default", "1", "tall"]).unwrap();
    assert_eq!((tall.text().unwrap().as_ref(), tall.condition().unwrap().as_ref()), ("32", "[$WIN32]"));
    assert_eq!(doc.text(&["Scheme", "Fonts", "Default", "1", "name"]).unwrap(), "Verdana");
    assert!(matches!(one.value(), Value::Block(b) if b.len() == 2));
}

#[test]
fn comments_end_at_a_line_feed_not_after_a_backslash() {
    let doc = Document::parse(b"\"a\" {\n\t// path\\\n\t\"hidden\" \"1\"\n\t\"seen\" \"2\"\n}\n").unwrap();
    let keys: Vec<_> = doc.root().pairs()[0].block().unwrap().iter().map(|p| p.key().into_owned()).collect();
    assert_eq!(keys, ["seen"]);
}

#[test]
fn quoted_text_may_span_lines_and_hold_braces() {
    let doc = Document::parse(b"\"a\" { \"t\" \"one\r\ntwo { } // no\" }").unwrap();
    assert_eq!(doc.text(&["a", "t"]).unwrap(), "one\r\ntwo { } // no");
}

#[test]
fn without_escapes_a_backslash_is_text() {
    let text = b"\"m\" { \"\\cfg\\\" { \"mod\" \"csgo\" } }";
    assert!(matches!(Document::parse(text), Err(Error::Unclosed { .. })));
    let doc = Document::parse_with(text, Options { escapes: false, ..Options::default() }).unwrap();
    assert_eq!(doc.get(&["m"]).unwrap().block().unwrap().pairs()[0].key(), "\\cfg\\");
    assert_eq!(doc.to_bytes(), text);
}

#[test]
fn unknown_escapes_are_kept_as_written() {
    let doc = Document::parse(b"\"a\" { \"p\" \"\\\\srv\\share\\x\\t\" }").unwrap();
    assert_eq!(doc.text(&["a", "p"]).unwrap(), "\\srv\\share\\x\t");
}
