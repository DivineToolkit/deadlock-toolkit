//! Edits change one value and keep every other byte, the encoding and the BOM.

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use s2_loc::{EditError, Encoding, LocFile, Locfail, Options};

const TEXT: &str = "\u{FEFF}\"lang\"\r\n{\r\n\t\"Tokens\"\r\n\t{\r\n\t\t// names\r\n\t\t\"hero_a:n\"\t\"Abrams\" // x\r\n\t\t\"hero_b:n\" \"#|m|#Bebop\"\r\n\t\t\"tab\" \"a\\tb\"\r\n\t}\r\n}\r\n";

fn open(bytes: &[u8]) -> LocFile {
    LocFile::parse(bytes, &Options::default()).unwrap()
}

#[test]
fn parse_and_write_back_is_identical() {
    assert_eq!(open(TEXT.as_bytes()).to_bytes(), TEXT.as_bytes());
}

#[test]
fn an_edit_changes_only_the_value() {
    let mut f = open(TEXT.as_bytes());
    f.set("hero_a", "Alexandrina é").unwrap();
    assert_eq!(f.to_bytes(), TEXT.replace("Abrams", "Alexandrina é").as_bytes());
    assert_eq!(f.get("HERO_A").as_deref(), Some("Alexandrina é"));
    assert_eq!(f.encoding(), Encoding::Utf8Bom);
}

#[test]
fn text_is_escaped_only_where_the_reader_needs_it() {
    let mut f = open(TEXT.as_bytes());
    f.set("hero_a", "say \"hi\"\nback\\slash \\n end\\").unwrap();
    assert_eq!(f.get("hero_a").as_deref(), Some("say \"hi\"\nback\\slash \\n end\\"));
    let bytes = f.to_bytes();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains(r#""say \"hi\"\nback\slash \\n end\\""#), "{text}");
    assert!(text.contains("\"hero_b:n\" \"#|m|#Bebop\""));
}

#[test]
fn the_same_text_leaves_the_bytes() {
    let mut f = open(TEXT.as_bytes());
    f.set("tab", "a\\tb").unwrap();
    assert_eq!(f.to_bytes(), TEXT.as_bytes());
}

#[test]
fn utf16_files_stay_utf16() {
    let mut bytes = vec![0xFF, 0xFE];
    let body = TEXT.trim_start_matches('\u{FEFF}');
    for u in body.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let mut f = open(&bytes);
    assert_eq!(f.to_bytes(), bytes);
    f.set("hero_a", "Абрамс \u{1F600}").unwrap();
    let mut want = vec![0xFF, 0xFE];
    for u in body.replace("Abrams", "Абрамс \u{1F600}").encode_utf16() {
        want.extend_from_slice(&u.to_le_bytes());
    }
    assert_eq!(f.to_bytes(), want);
    assert_eq!(f.encoding(), Encoding::Utf16Le);
}

#[test]
fn the_pair_that_decides_is_edited() {
    let text = "\"lang\" { \"Tokens\" { \"x\" \"1\" \"X\" \"2\" \"y\" \"3\" } }";
    let mut f = open(text.as_bytes());
    f.set("x", "9").unwrap();
    assert_eq!(f.to_bytes(), text.replace("\"2\"", "\"9\"").as_bytes());
    assert_eq!(f.get("x").as_deref(), Some("9"));
}

#[test]
fn edits_that_cannot_be_written() {
    let mut f = open(TEXT.as_bytes());
    assert_eq!(f.set("nobody", "x"), Err(EditError::NotFound { name: "nobody".into() }));
    assert_eq!(f.set("hero_a", "a\0b"), Err(EditError::Nul));
    assert!(matches!(f.set("hero_a", &"v".repeat(24576)), Err(EditError::TooLong { .. })));
    assert_eq!(f.set_value(9, "x"), Err(EditError::Index { index: 9, len: 3 }));
    let mut g = open(b"\"lang\" { \"Tokens\" { \"x\" \"{\" \"y\" { } }");
    assert_eq!(g.get("x").as_deref(), Some("{"));
    assert_eq!(g.set("y", "1"), Err(EditError::NotQuoted));
    let mut h = open(b"\"lang\" { \"Tokens\" { \"x\" \"1");
    assert_eq!(h.set("x", "2"), Err(EditError::NotQuoted));
    // A refused edit leaves the file as it was.
    assert_eq!(f.to_bytes(), TEXT.as_bytes());
}

fn german(text: &str) -> LocFile {
    LocFile::parse(text.as_bytes(), &Options::default().with_language("german")).unwrap()
}

#[test]
fn an_edit_that_adds_a_locfail_is_refused() {
    let text = "\"lang\" { \"Tokens\" { \"hero_a:n\" \"#|m|#Abrams\" \"hero_b:n\" \"Bebop\" } }";
    let mut f = german(text);
    assert!(f.reports_failure());
    // German `:n` tokens need a gender.
    assert_eq!(f.set("hero_a", "Abrams"), Err(EditError::Locfail { added: vec![Locfail::NoGender] }));
    assert_eq!(f.set("hero_a", "#|x|#Abrams"), Err(EditError::Locfail { added: vec![Locfail::VariantNoGender] }));
    assert_eq!(f.to_bytes(), text.as_bytes());
    f.set("hero_a", "#|f|#Abrama").unwrap();
    // A LOCFAIL the file already had is not added by editing its pair.
    f.set("hero_b", "Bebop 2").unwrap();
    f.set("hero_b", "#|m|#Bebop").unwrap();
    assert!(!f.reports_failure());
}

#[test]
fn a_fixed_locfail_can_be_restored_and_an_unchecked_edit_can_add_one() {
    let text = "\"lang\" { \"Tokens\" { \"hero_b:n\" \"Bebop\" } }";
    let base = german(text);
    let mut f = base.clone();
    f.set("hero_b", "#|m|#Bebop").unwrap();
    f.restore(&base, "hero_b").unwrap();
    assert_eq!(f.to_bytes(), text.as_bytes());
    let mut g = base.clone();
    g.set("hero_b", "#|m|#Bebop").unwrap();
    g.set_against(&base, "hero_b", "Bebop").unwrap();
    assert_eq!(g.to_bytes(), text.as_bytes());
    // Only the base's own LOCFAILs are let through.
    let mut h = base.clone();
    assert_eq!(h.set_against(&base, "hero_b", "#|x|#Bebop"), Err(EditError::Locfail { added: vec![Locfail::VariantNoGender] }));
    let mut ok = german("\"lang\" { \"Tokens\" { \"hero_a:n\" \"#|m|#Abrams\" } }");
    ok.set_unchecked("hero_a", "Abrams").unwrap();
    assert!(ok.reports_failure());
}

#[test]
fn a_restore_puts_the_original_bytes_back() {
    let text = "\"lang\" { \"Tokens\" { \"a\" \"two\nlines \\t\" \"b\" \"x\" } }";
    let base = open(text.as_bytes());
    let mut f = base.clone();
    f.set("a", "new").unwrap();
    f.set("b", "y").unwrap();
    // Setting the text again writes `\n`; a restore writes the raw line feed back.
    let mut g = f.clone();
    g.set("a", "two\nlines \\t").unwrap();
    assert_ne!(g.to_bytes(), text.as_bytes());
    f.restore(&base, "a").unwrap();
    f.restore(&base, "B").unwrap();
    assert_eq!(f.to_bytes(), text.as_bytes());
    assert_eq!(f.restore(&base, "zzz"), Err(EditError::NotFound { name: "zzz".into() }));
    // Across encodings the raw text is carried over.
    let mut wide = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        wide.extend_from_slice(&u.to_le_bytes());
    }
    let mut w = open(&wide);
    w.set("a", "other").unwrap();
    w.restore(&base, "a").unwrap();
    assert_eq!(w.to_bytes(), wide);
}
