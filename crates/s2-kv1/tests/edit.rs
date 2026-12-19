//! Edits change only what they name, and new lines copy the layout around them.

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use s2_kv1::{Document, EditError, New, Options, MAX_DEPTH_LIMIT};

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
    let want = "\u{feff}\"lang\"\r\n{\r\n\t\"Tokens\"\r\n\t{\r\n\t\t\"hero_first:n\" \"First\"\r\n\t\t// names\r\n\t\t\"hero_hornet:n\" \"Vindicta\"\r\n\t\t\"hero_mid:n\" \"Mid\"\r\n\t\t\"hero_bull:n\" \"Abrams\" // tank\r\n\t\t\"hero_astro:n\" \"Holliday\"\r\n\t\t\"hero_new:n\" \"New\"\r\n\t}\r\n}\r\n";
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
    let mut doc = Document::parse_with(b"\"m\" { \"\\cfg\\\" \"x\" }", Options::default().with_escapes(false)).unwrap();
    let block = doc.block_mut(&["m"]).unwrap();
    assert_eq!(block.pairs_mut()[0].set_text("a\"b"), Err(EditError::Unquotable("a\"b".into())));
    block.pairs_mut()[0].set_text("\\new\\").unwrap();
    assert_eq!(text(&doc), "\"m\" { \"\\cfg\\\" \"\\new\\\" }");
}

fn keys(doc: &Document, path: &[&str]) -> Vec<String> {
    let block = if path.is_empty() { doc.root() } else { doc.get(path).unwrap().block().unwrap() };
    block.iter().map(|p| p.key().into_owned()).collect()
}

#[test]
fn a_nul_byte_is_refused_by_every_edit_that_takes_text() {
    for escapes in [true, false] {
        let options = Options::default().with_escapes(escapes);
        let mut doc = Document::parse_with(b"\"a\" { \"k\" \"v\" }", options).unwrap();
        let before = doc.to_bytes();
        assert_eq!(doc.set_text(&["a", "k"], "x\0y"), Err(EditError::Nul("x\0y".into())));
        assert_eq!(doc.get_mut(&["a", "k"]).unwrap().set_raw("x\0y"), Err(EditError::Nul("x\0y".into())));
        let block = doc.block_mut(&["a"]).unwrap();
        assert_eq!(block.push("n\0", New::Text("v")).err(), Some(EditError::Nul("n\0".into())));
        assert_eq!(block.push("n", New::Text("v\0")).err(), Some(EditError::Nul("v\0".into())));
        assert_eq!(block.insert(0, "\0", New::Block).err(), Some(EditError::Nul("\0".into())));
        assert_eq!(doc.to_bytes(), before);
    }
    let mut bare = Document::parse(b"k v").unwrap();
    assert_eq!(bare.set_text(&["k"], "a\0").err(), Some(EditError::Nul("a\0".into())));
}

#[test]
fn appending_leaves_the_comment_after_the_last_pair_on_its_line() {
    let mut doc = Document::parse(b"\"a\"\n{\n\t\"x\" \"1\"\n\t\"y\" \"2\" // about y\n}\n").unwrap();
    doc.block_mut(&["a"]).unwrap().push("z", New::Text("3")).unwrap();
    assert_eq!(text(&doc), "\"a\"\n{\n\t\"x\" \"1\"\n\t\"y\" \"2\" // about y\n\t\"z\" \"3\"\n}\n");
    let mut doc = Document::parse(b"\"a\"\n{\n\t\"x\" \"1\"\n\t\"y\" { } // about y\n}\n").unwrap();
    doc.block_mut(&["a"]).unwrap().push("z", New::Text("3")).unwrap();
    assert_eq!(text(&doc), "\"a\"\n{\n\t\"x\" \"1\"\n\t\"y\" { } // about y\n\t\"z\" \"3\"\n}\n");
    let mut doc = Document::parse(b"\"a\" { } // about a\n").unwrap();
    doc.root_mut().push("b", New::Block).unwrap();
    assert_eq!(text(&doc), "\"a\" { } // about a\n\"b\"\n{\n}\n");
    let mut doc = Document::parse(b"\"a\" { } // about a").unwrap();
    doc.root_mut().push("b", New::Text("1")).unwrap();
    assert_eq!(text(&doc), "\"a\" { } // about a\n\"b\"\t\"1\"");
    assert_eq!(keys(&doc, &[]), ["a", "b"]);
}

#[test]
fn a_comment_continued_by_a_backslash_runs_over_the_line_break() {
    let src = "\"a\"\n{\n\t\"x\" \"1\" // c\\\n\tinside comment\n\t\"y\" \"2\"\n}\n";
    let mut doc = Document::parse(src.as_bytes()).unwrap();
    assert_eq!(keys(&doc, &["a"]), ["x", "y"]);
    doc.remove(&["a", "x"]).unwrap();
    assert_eq!(text(&doc), "\"a\"\n{\n\t\"y\" \"2\"\n}\n");
    let mut doc = Document::parse(src.as_bytes()).unwrap();
    doc.block_mut(&["a"]).unwrap().insert(1, "n", New::Text("0")).unwrap();
    let again = Document::parse(&doc.to_bytes()).unwrap();
    assert_eq!(keys(&again, &["a"]), ["x", "n", "y"]);
    let tail = "\"a\"\n{\n\t\"x\" \"1\" // c\\\n\tstill comment\n}\n";
    let mut doc = Document::parse(tail.as_bytes()).unwrap();
    doc.block_mut(&["a"]).unwrap().push("z", New::Text("3")).unwrap();
    assert_eq!(text(&doc), "\"a\"\n{\n\t\"x\" \"1\" // c\\\n\tstill comment\n\t\"z\" \"3\"\n}\n");
    assert_eq!(keys(&Document::parse(&doc.to_bytes()).unwrap(), &["a"]), ["x", "z"]);
}

#[test]
fn raw_text_must_be_one_quoted_value() {
    for escapes in [true, false] {
        let options = Options::default().with_escapes(escapes);
        let mut doc = Document::parse_with(b"\"a\" { \"k\" \"v\" \"k2\" \"w\" }", options).unwrap();
        let before = doc.to_bytes();
        let pair = doc.get_mut(&["a", "k"]).unwrap();
        for raw in ["x\" \"y", "x\"", "\"", "x\0"] {
            assert!(pair.set_raw(raw).is_err(), "{raw:?} escapes {escapes}");
        }
        assert_eq!(doc.to_bytes(), before);
        let pair = doc.get_mut(&["a", "k"]).unwrap();
        pair.set_raw("a\nb // c { }").unwrap();
        let again = Document::parse_with(&doc.to_bytes(), options).unwrap();
        assert_eq!(keys(&again, &["a"]), ["k", "k2"]);
        assert_eq!(again.text(&["a", "k"]).unwrap().replace("\\n", "\n"), "a\nb // c { }");
    }
    let mut doc = Document::parse(b"\"a\" { \"k\" \"v\" }").unwrap();
    let pair = doc.get_mut(&["a", "k"]).unwrap();
    assert_eq!(pair.set_raw("a\\"), Err(EditError::BadRaw("a\\".into())));
    assert_eq!(pair.set_raw("a\\\\").map(|()| pair.text().unwrap().into_owned()), Ok("a\\".into()));
}

#[test]
fn blocks_cannot_nest_deeper_than_the_parser_reads() {
    let mut doc = Document::parse(b"").unwrap();
    let mut block = doc.root_mut();
    for _ in 0..MAX_DEPTH_LIMIT {
        block = block.push("k", New::Block).unwrap().block_mut().unwrap();
    }
    assert_eq!(block.push("k", New::Block).err(), Some(EditError::TooDeep { max: MAX_DEPTH_LIMIT }));
    block.push("t", New::Text("v")).unwrap();
    let bytes = doc.to_bytes();
    let deep = Options::default().with_max_depth(usize::MAX);
    let read = std::thread::Builder::new().spawn(move || Document::parse_with(&bytes, deep).map(|d| d.to_bytes())).unwrap().join().unwrap();
    assert!(read.is_ok(), "{read:?}");
}

#[test]
fn removing_a_pair_keeps_the_next_one_on_its_own_line() {
    let src = "\"a\"\n{\n\t\"x\" \"1\" \"y\" \"2\"\n\t\"z\" \"3\"\n}\n";
    let mut doc = Document::parse(src.as_bytes()).unwrap();
    doc.remove(&["a", "x"]).unwrap();
    assert_eq!(text(&doc), "\"a\"\n{\n\t\"y\" \"2\"\n\t\"z\" \"3\"\n}\n");
    let src = "\"a\"\n{\n\t// about x\n\t\"x\" \"1\" \"y\" \"2\"\n}\n";
    let mut doc = Document::parse(src.as_bytes()).unwrap();
    doc.remove(&["a", "x"]).unwrap();
    assert_eq!(text(&doc), "\"a\"\n{\n\t// about x\n\t\"y\" \"2\"\n}\n");
    let src = "\"a\"\n{\n\t// about x\n\t\"x\" \"1\" }\n";
    let mut doc = Document::parse(src.as_bytes()).unwrap();
    doc.remove(&["a", "x"]).unwrap();
    assert_eq!(keys(&Document::parse(&doc.to_bytes()).unwrap(), &[]), ["a"]);
}

#[test]
fn inserting_first_leaves_the_comment_above_the_old_first_pair() {
    let mut doc = Document::parse(b"\"a\"\n{\n\t// about x\n\t\"x\" \"1\"\n}\n").unwrap();
    doc.block_mut(&["a"]).unwrap().insert(0, "n", New::Text("0")).unwrap();
    assert_eq!(text(&doc), "\"a\"\n{\n\t\"n\" \"0\"\n\t// about x\n\t\"x\" \"1\"\n}\n");
    let mut doc = Document::parse(b"\"a\" { // header\n\t// about x\n\t\"x\" \"1\"\n}\n").unwrap();
    doc.block_mut(&["a"]).unwrap().insert(0, "n", New::Text("0")).unwrap();
    assert_eq!(text(&doc), "\"a\" { // header\n\t\"n\" \"0\"\n\t// about x\n\t\"x\" \"1\"\n}\n");
}

#[test]
fn an_empty_block_gets_the_indentation_of_the_file() {
    let mut doc = Document::parse(b"\"a\"\n{\n    \"b\" \"1\"\n    \"e\"\n    {\n    }\n}\n").unwrap();
    doc.block_mut(&["a", "e"]).unwrap().push("k", New::Text("v")).unwrap();
    assert_eq!(text(&doc), "\"a\"\n{\n    \"b\" \"1\"\n    \"e\"\n    {\n        \"k\"\t\"v\"\n    }\n}\n");
    let mut doc = Document::parse(b"\"a\"\n{\n  \"b\" \"1\"\n  \"e\" { }\n  \"f\"\n  {\n  }\n}\n").unwrap();
    doc.block_mut(&["a", "f"]).unwrap().push("k", New::Text("v")).unwrap();
    assert_eq!(text(&doc), "\"a\"\n{\n  \"b\" \"1\"\n  \"e\" { }\n  \"f\"\n  {\n    \"k\"\t\"v\"\n  }\n}\n");
}

#[test]
fn removing_a_first_pair_takes_its_trailing_comment_with_it() {
    let cases = [
        ("x 1 // c\\\ny 2\nz 3", "z 3"),
        ("x 1 // c\ny 2", "y 2"),
        ("\"a\" { x 1 // c\\\ny 2\n\tz 3\n}\n", "\"a\" {\n\tz 3\n}\n"),
        ("\"a\" { x 1 // c\n\ty 2\n}\n", "\"a\" {\n\ty 2\n}\n"),
        ("x 1 // c\r\ny 2\r\n", "y 2\r\n"),
    ];
    for (src, want) in cases {
        let mut doc = Document::parse(src.as_bytes()).unwrap();
        doc.remove(if src.starts_with('"') { &["a", "x"] } else { &["x"] }).unwrap();
        assert_eq!(text(&doc), want, "{src:?}");
    }
}

#[test]
fn pushing_after_a_continued_comment_at_the_end_needs_the_line_break_that_ends_it() {
    let mut doc = Document::parse(b"x 1 // c\\\n").unwrap();
    doc.root_mut().push("z", New::Text("3")).unwrap();
    assert_eq!(text(&doc), "x 1 // c\\\n\n\"z\" \"3\"");
    assert_eq!(keys(&Document::parse(&doc.to_bytes()).unwrap(), &[]), ["x", "z"]);
}

#[test]
fn removing_the_last_pair_takes_a_comment_that_runs_to_the_end_of_the_file() {
    let cases = [("a 1\nb 2 // c", "a 1"), ("a 1\nb 2 // c\\\nmore", "a 1"), ("b 2 // c", ""), ("a 1\r\nb 2 // c", "a 1")];
    for (src, want) in cases {
        let mut doc = Document::parse(src.as_bytes()).unwrap();
        doc.remove(&["b"]).unwrap();
        assert_eq!(text(&doc), want, "{src:?}");
    }
}
