//! Malformed and hostile text returns errors: no panic, no hang, bounded depth and size.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

use s2_kv1::{Document, Error, New, Options, Result, DEFAULT_MAX_HEAP, MAX_DEPTH, MAX_DEPTH_LIMIT};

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
        let options = Options::default().with_escapes(escapes);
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
    let three = Options::default().with_max_depth(3);
    assert!(matches!(timed(nest(4).as_bytes(), three, "own limit"), Err(Error::TooDeep { max: 3, .. })));
}

#[test]
fn size_is_bounded() {
    let small = Options::default().with_max_len(16);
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

#[test]
fn a_backslash_does_not_hide_a_nul() {
    assert_eq!(Document::parse(b"\"a\\\0\" b").err(), Some(Error::Nul { line: 1 }));
    assert_eq!(Document::parse(b"\"a\" \"b\n\\\0\"").err(), Some(Error::Nul { line: 2 }));
    let off = Options::default().with_escapes(false);
    assert_eq!(Document::parse_with(b"\"a\\\0\" b", off).err(), Some(Error::Nul { line: 1 }));
}

#[test]
fn the_heap_budget_stops_dense_input_while_parsing() {
    let small = Options::default().with_max_heap_bytes(64 << 10);
    let dense = "a{}".repeat(200_000);
    assert_eq!(timed(dense.as_bytes(), small, "dense blocks").err(), Some(Error::OverBudget { max: 64 << 10 }));
    let pairs = "a b ".repeat(200_000);
    assert!(matches!(timed(pairs.as_bytes(), small, "dense pairs"), Err(Error::OverBudget { .. })));
    let bare = "a ".repeat(200_000);
    assert!(matches!(timed(bare.as_bytes(), small, "keys only"), Err(Error::OverBudget { .. }) | Err(Error::MissingValue { .. })));
    assert!(timed(b"a{} b c", small, "small input").is_ok());
    assert_eq!(Options::default().max_heap_bytes, DEFAULT_MAX_HEAP);
    assert_eq!(DEFAULT_MAX_HEAP, 256 << 20);
}

#[test]
fn the_budget_is_a_real_bound_on_parsed_size() {
    let dense = "a{}".repeat(100_000);
    let mut lo = 0;
    let mut hi = 64 << 20;
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        let options = Options::default().with_max_heap_bytes(mid);
        if Document::parse_with(dense.as_bytes(), options).is_ok() {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    // 100k pairs cost at least their struct size each, and the budget must see that.
    assert!(hi >= 100_000 * 100, "{hi}");
}

#[test]
fn max_depth_is_clamped_to_a_fixed_limit() {
    let nest = |n: usize| format!("{}{}", "\"k\" { ".repeat(n), "} ".repeat(n));
    let huge = Options::default().with_max_depth(usize::MAX);
    let at = std::thread::Builder::new()
        .spawn(move || Document::parse_with(nest(MAX_DEPTH_LIMIT).as_bytes(), huge).map(|d| d.to_bytes().len()))
        .unwrap()
        .join()
        .unwrap();
    assert!(at.is_ok(), "{at:?}");
    let over = format!("{}{}", "\"k\" { ".repeat(MAX_DEPTH_LIMIT + 1), "} ".repeat(MAX_DEPTH_LIMIT + 1));
    assert_eq!(Document::parse_with(over.as_bytes(), huge).err(), Some(Error::TooDeep { line: 1, max: MAX_DEPTH_LIMIT }));
    let million = "\"k\" {".repeat(1_000_000);
    assert!(matches!(Document::parse_with(million.as_bytes(), huge), Err(Error::TooDeep { max: MAX_DEPTH_LIMIT, .. })));
}

#[test]
fn utf16_documents_write_every_edit_back_unchanged() {
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend("\"a\" { \"k\" \"v\" }".encode_utf16().flat_map(u16::to_le_bytes));
    let mut doc = Document::parse(&bytes).unwrap();
    let text = "caf\u{e9} \u{1f600} \u{fffd}";
    doc.block_mut(&["a"]).unwrap().push("n", New::Text(text)).unwrap();
    doc.get_mut(&["a", "k"]).unwrap().set_raw("\u{1f600}").unwrap();
    let again = Document::parse(&doc.to_bytes()).unwrap();
    assert_eq!(again.text(&["a", "n"]).unwrap(), text);
    assert_eq!(again.text(&["a", "k"]).unwrap(), "\u{1f600}");
}

#[test]
fn the_deepest_tree_can_be_written_cloned_compared_printed_and_dropped_on_a_small_stack() {
    let text = format!("{}{}", "\"k\" { ".repeat(MAX_DEPTH_LIMIT), "} ".repeat(MAX_DEPTH_LIMIT));
    let deep = Options::default().with_max_depth(usize::MAX);
    let ok = std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            let doc = Document::parse_with(text.as_bytes(), deep).unwrap();
            let copy = doc.clone();
            assert_eq!(doc.to_bytes(), text.as_bytes());
            assert!(doc == copy && !format!("{doc:?}").is_empty());
        })
        .unwrap()
        .join();
    assert!(ok.is_ok());
}
