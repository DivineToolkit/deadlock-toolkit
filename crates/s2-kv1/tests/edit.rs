//! Edits change only what they name, and new lines copy the layout around them.

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use s2_kv1::{Document, EditError, New, Options};

const LOC: &str = "\u{feff}\"lang\"\r\n{\r\n\t\"Tokens\"\r\n\t{\r\n\t\t// names\r\n\t\t\"hero_hornet:n\" \"Vindicta\"\r\n\t\t\"hero_bull:n\" \"Abrams\" // tank\r\n\t\t\"hero_astro:n\" \"Holliday\"\r\n\t}\r\n}\r\n";

const GI: &str = "\"GameInfo\"\n{\n\tFileSystem\n\t{\n\t\tSearchPaths\n\t\t{\n\t\t\tGame\t\t\t\tcitadel\n\t\t\tGame\t\t\t\tcore\n\t\t}\n\t}\n}\n";

fn loc() -> Document {
    Document::parse(LOC.as_bytes()).unwrap()
}

fn text(doc: &Document) -> String {
    String::from_utf8(doc.to_bytes()).unwrap()
}

#[test]
fn setting_text_changes_only_that_value() {
    let mut doc = loc();
    doc.set_text(&["lang", "Tokens", "hero_bull:n"], "Bob \"the\" Tank").unwrap();
    assert_eq!(text(&doc), LOC.replace("\"Abrams\"", "\"Bob \\\"the\\\" Tank\""));
    doc.set_text(&["lang", "Tokens", "hero_bull:n"], "Abrams").unwrap();
    assert_eq!(text(&doc), LOC);
}

#[test]
fn bare_values_stay_bare_when_they_can() {
    let mut doc = Document::parse(GI.as_bytes()).unwrap();
    let paths = doc.block_mut(&["GameInfo", "FileSystem", "SearchPaths"]).unwrap();
    paths.pairs_mut()[0].set_text("citadel/addons").unwrap();
    paths.pairs_mut()[1].set_text("my mods").unwrap();
    assert_eq!(text(&doc), GI.replace("Game\t\t\t\tcitadel\n", "Game\t\t\t\tcitadel/addons\n").replace("\t\t\t\tcore", "\t\t\t\t\"my mods\""));
}

#[test]
fn raw_text_is_written_as_given_when_it_stays_in_its_quotes() {
    let mut doc = loc();
    let pair = doc.get_mut(&["lang", "Tokens", "hero_astro:n"]).unwrap();
    pair.set_raw("Holli\\nday").unwrap();
    assert_eq!(pair.text().unwrap(), "Holli\nday");
    assert_eq!(pair.set_raw("bad\"quote"), Err(EditError::BadRaw("bad\"quote".into())));
    assert_eq!(pair.set_raw("ends\\"), Err(EditError::BadRaw("ends\\".into())));
}

#[test]
fn inserting_copies_indentation_line_endings_and_spacing() {
    let mut doc = loc();
    let tokens = doc.block_mut(&["lang", "Tokens"]).unwrap();
    tokens.push("hero_new:n", New::Text("New")).unwrap();
    tokens.insert(1, "hero_mid:n", New::Text("Mid")).unwrap();
    tokens.insert(0, "hero_first:n", New::Text("First")).unwrap();
    let want = "\u{feff}\"lang\"\r\n{\r\n\t\"Tokens\"\r\n\t{\r\n\t\t// names\r\n\t\t\"hero_first:n\" \"First\"\r\n\t\t\"hero_hornet:n\" \"Vindicta\"\r\n\t\t\"hero_mid:n\" \"Mid\"\r\n\t\t\"hero_bull:n\" \"Abrams\" // tank\r\n\t\t\"hero_astro:n\" \"Holliday\"\r\n\t\t\"hero_new:n\" \"New\"\r\n\t}\r\n}\r\n";
    assert_eq!(text(&doc), want);
    assert_eq!(Document::parse(want.as_bytes()).unwrap().text(&["lang", "tokens", "hero_mid:n"]).unwrap(), "Mid");
}

#[test]
fn inserting_a_block_and_filling_it() {
    let mut doc = Document::parse(GI.as_bytes()).unwrap();
    let fs = doc.block_mut(&["GameInfo", "FileSystem"]).unwrap();
    let extra = fs.push("Extra", New::Block).unwrap().block_mut().unwrap();
    extra.push("a", New::Text("1")).unwrap();
    extra.push("b", New::Text("2")).unwrap();
    let want = GI.replace("\t\t}\n\t}\n}\n", "\t\t}\n\t\t\"Extra\"\n\t\t{\n\t\t\t\"a\"\t\"1\"\n\t\t\t\"b\"\t\"2\"\n\t\t}\n\t}\n}\n");
    assert_eq!(text(&doc), want);
}

#[test]
fn inserting_into_empty_and_one_line_blocks() {
    let mut doc = Document::parse(b"\"a\"\n{\n\t\"e\"\n\t{\n\t}\n\t\"i\" {}\n}\n").unwrap();
    doc.block_mut(&["a", "e"]).unwrap().push("k", New::Text("v")).unwrap();
    doc.block_mut(&["a", "i"]).unwrap().push("k", New::Text("v")).unwrap();
    assert_eq!(text(&doc), "\"a\"\n{\n\t\"e\"\n\t{\n\t\t\"k\"\t\"v\"\n\t}\n\t\"i\" { \"k\"\t\"v\" }\n}\n");
    let mut empty = Document::parse(b"").unwrap();
    empty.root_mut().push("lang", New::Block).unwrap();
    assert_eq!(text(&empty), "\"lang\" {}");
}

#[test]
fn removing_takes_the_line_and_its_trailing_comment() {
    let mut doc = loc();
    let bull = doc.remove(&["lang", "Tokens", "hero_bull:n"]).unwrap();
    assert_eq!(bull.text().unwrap(), "Abrams");
    assert_eq!(text(&doc), LOC.replace("\t\t\"hero_bull:n\" \"Abrams\" // tank\r\n", ""));
    doc.remove(&["lang", "Tokens", "hero_hornet:n"]).unwrap();
    doc.remove(&["lang", "Tokens", "hero_astro:n"]).unwrap();
    assert_eq!(text(&doc), "\u{feff}\"lang\"\r\n{\r\n\t\"Tokens\"\r\n\t{\r\n\t\t// names\r\n\t}\r\n}\r\n");
    let mut one_line = Document::parse(b"\"a\" { \"x\" \"1\" \"y\" \"2\" }").unwrap();
    one_line.remove(&["a", "x"]).unwrap();
    assert_eq!(text(&one_line), "\"a\" { \"y\" \"2\" }");
}

#[test]
fn insert_then_remove_gives_the_original_back() {
    let mut doc = loc();
    doc.block_mut(&["lang", "Tokens"]).unwrap().insert(2, "x", New::Text("y")).unwrap();
    doc.remove(&["lang", "Tokens", "x"]).unwrap();
    assert_eq!(text(&doc), LOC);
}

#[test]
fn edits_report_what_went_wrong() {
    let mut doc = loc();
    let path = |p: &[&str]| p.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(doc.set_text(&["lang", "nope"], "x"), Err(EditError::NotFound { path: path(&["lang", "nope"]) }));
    assert_eq!(doc.set_text(&["lang", "Tokens"], "x"), Err(EditError::NotText { path: path(&["lang", "Tokens"]) }));
    assert_eq!(doc.block_mut(&["lang", "Tokens", "hero_bull:n"]).err(), Some(EditError::NotABlock { path: path(&["lang", "Tokens", "hero_bull:n"]) }));
    assert_eq!(doc.root_mut().insert(5, "k", New::Block).err(), Some(EditError::Index { index: 5, len: 1 }));
    assert_eq!(doc.remove(&[]).err(), Some(EditError::NotFound { path: vec![] }));
    assert!(doc.root_mut().remove(3).is_none());
    assert_eq!(text(&doc), LOC);
}

#[test]
fn without_escapes_quotes_cannot_be_written() {
    let mut doc = Document::parse_with(b"\"m\" { \"\\cfg\\\" \"x\" }", Options { escapes: false, ..Options::default() }).unwrap();
    let block = doc.block_mut(&["m"]).unwrap();
    assert_eq!(block.pairs_mut()[0].set_text("a\"b"), Err(EditError::Unquotable("a\"b".into())));
    block.pairs_mut()[0].set_text("\\new\\").unwrap();
    assert_eq!(text(&doc), "\"m\" { \"\\cfg\\\" \"\\new\\\" }");
}
