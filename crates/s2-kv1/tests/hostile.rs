//! Malformed and hostile text returns errors: no panic, no hang, bounded depth and size.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

use s2_kv1::{Document, Error, Options, Result, MAX_DEPTH};

const LIMIT: Duration = Duration::from_secs(5);

const SAMPLE: &[u8] =
    b"\xEF\xBB\xBF\"lang\"\r\n{\r\n\t// c\\\r\n\t\"Tokens\" [$WIN32]\r\n\t{\r\n\t\t\"a\" = \"x \\\" y\"\t[$X]\r\n\t\tbare value\r\n\t}\r\n}\r\n";

/// Parses without a panic and within the time bound; a success must write back the same bytes.
fn timed(text: &[u8], options: Options, case: &str) -> Result<Document> {
    let start = Instant::now();
    let r = catch_unwind(AssertUnwindSafe(|| Document::parse_with(text, options))).unwrap_or_else(|_| panic!("parse panicked: {case}"));
    assert!(start.elapsed() < LIMIT, "parse took {:?}: {case}", start.elapsed());
    if let Ok(doc) = &r {
        assert_eq!(doc.to_bytes(), text, "{case}");
    }
    r
}

#[test]
fn every_truncation_is_handled() {
    for escapes in [true, false] {
        let options = Options { escapes, ..Options::default() };
        for len in 0..SAMPLE.len() {
            let _ = timed(&SAMPLE[..len], options, &format!("cut at {len}, escapes {escapes}"));
        }
    }
}

#[test]
fn every_byte_replaced_is_handled() {
    for at in 0..SAMPLE.len() {
        for b in [0u8, b'"', b'{', b'}', b'[', b']', b'\\', b'/', b'=', b'\n', 0xFF] {
            let mut text = SAMPLE.to_vec();
            text[at] = b;
            let _ = timed(&text, Options::default(), &format!("byte {at} = {b:#04x}"));
        }
    }
}

#[test]
fn nesting_is_bounded() {
    let nest = |n: usize| format!("{}{}", "\"k\" { ".repeat(n), "} ".repeat(n));
    assert!(timed(nest(MAX_DEPTH).as_bytes(), Options::default(), "at the limit").is_ok());
    assert!(matches!(timed(nest(MAX_DEPTH + 1).as_bytes(), Options::default(), "one past"), Err(Error::TooDeep { max: MAX_DEPTH, .. })));
    let deep = "\"k\" {".repeat(1_000_000);
    assert!(matches!(timed(deep.as_bytes(), Options::default(), "a million opens"), Err(Error::TooDeep { line: 1, .. })));
    let three = Options { max_depth: 3, ..Options::default() };
    assert!(matches!(timed(nest(4).as_bytes(), three, "own limit"), Err(Error::TooDeep { max: 3, .. })));
}

#[test]
fn size_is_bounded() {
    let small = Options { max_len: 16, ..Options::default() };
    assert_eq!(timed(&[b' '; 17], small, "17 bytes").err(), Some(Error::TooLarge { len: 17, max: 16 }));
    assert!(timed(&[b' '; 16], small, "16 bytes").is_ok());
}

#[test]
fn large_flat_input_parses_in_linear_time() {
    let pairs = "\"key\" \"value\"\n".repeat(400_000);
    assert_eq!(timed(pairs.as_bytes(), Options::default(), "pairs").unwrap().root().len(), 400_000);
    let blocks = "\"a\"{}".repeat(400_000);
    assert_eq!(timed(blocks.as_bytes(), Options::default(), "blocks").unwrap().root().len(), 400_000);
    let brackets = format!("\"a\" {{ k [{} }}", "x ".repeat(1_000_000));
    let _ = timed(brackets.as_bytes(), Options::default(), "open bracket");
    let quote = format!("\"a\" {{ \"k\" \"{}", "\\\"".repeat(1_000_000));
    assert!(matches!(timed(quote.as_bytes(), Options::default(), "open quote"), Err(Error::Unclosed { line: 1, .. })));
}

#[test]
fn errors_name_the_line() {
    let parse = |t: &[u8]| Document::parse(t).err();
    assert_eq!(parse(b"\"a\"\n{\n\t\"k\" \"v\n"), Some(Error::Unclosed { line: 3, what: "a quoted string" }));
    assert_eq!(parse(b"\"a\"\n{\n\t\"k\" \"v\"\n"), Some(Error::Unclosed { line: 2, what: "a block" }));
    assert_eq!(parse(b"\"a\" {}\n}"), Some(Error::StrayClose { line: 2 }));
    assert_eq!(parse(b"\"a\" {\n\"k\"\n}"), Some(Error::MissingValue { line: 2 }));
    assert_eq!(parse(b"\"a\" {\n{"), Some(Error::ExpectedKey { line: 2, found: "`{`" }));
    assert_eq!(parse(b"\"a\" {\n= 1 }"), Some(Error::ExpectedKey { line: 2, found: "`=`" }));
    assert_eq!(parse(b"\"a\" {\n[$X] }"), Some(Error::ExpectedKey { line: 2, found: "a condition" }));
    assert_eq!(parse(b"\"a\" {\n\"k\" \"v\0\" }"), Some(Error::Nul { line: 2 }));
    assert_eq!(parse(b"\"a\"\n\0"), Some(Error::Nul { line: 2 }));
    assert_eq!(parse(b"\xFF\xFE\"\0a"), Some(Error::OddUtf16));
    assert_eq!(parse(b"\xFF\xFE\"\0\x00\xD8\"\0"), Some(Error::BadUtf16 { at: 4 }));
}
