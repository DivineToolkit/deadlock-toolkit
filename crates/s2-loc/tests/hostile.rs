//! Malformed and hostile text: no panic, no hang, bounded size; edits on any file keep the other bytes.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

use s2_loc::{Error, LocFile, Options};

const LIMIT: Duration = Duration::from_secs(5);

const SAMPLE: &[u8] = b"\xEF\xBB\xBF\"lang\"\r\n{\r\n\t// c\\\r\n\t\"Tokens\"\r\n\t{\r\n\t\t\"a:n\" \"#|m,2|#x \\\" y\"\t[$WIN32]\r\n\t\t\"b{q}:nl\" \"\\n\"\r\n\t\t\"[english]c\" \"\"\r\n\t}\r\n}\r\n";

fn timed(text: &[u8], options: &Options, case: &str) -> Result<LocFile, Error> {
    let start = Instant::now();
    let r = catch_unwind(AssertUnwindSafe(|| LocFile::parse(text, options))).unwrap_or_else(|_| panic!("parse panicked: {case}"));
    assert!(start.elapsed() < LIMIT, "parse took {:?}: {case}", start.elapsed());
    if let Ok(f) = &r {
        assert_eq!(f.as_bytes(), text, "{case}");
        let mut g = f.clone();
        for i in 0..f.pairs().len().min(8) {
            let before = g.to_bytes();
            if g.set_value(i, "edited \"x\"\n").is_err() {
                assert_eq!(g.to_bytes(), before, "refused edit changed bytes: {case}");
            }
        }
    }
    r
}

fn utf16(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for u in String::from_utf8_lossy(bytes).encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

#[test]
fn every_truncation_is_handled() {
    for lang in ["english", "german", "klingon"] {
        let o = Options::default().with_language(lang);
        for len in 0..SAMPLE.len() {
            let _ = timed(&SAMPLE[..len], &o, &format!("cut at {len}, {lang}"));
        }
        let wide = utf16(&SAMPLE[3..]);
        for len in 0..wide.len() {
            let _ = timed(&wide[..len], &o, &format!("utf16 cut at {len}, {lang}"));
        }
    }
}

#[test]
fn every_byte_replaced_is_handled() {
    for at in 0..SAMPLE.len() {
        for b in [0u8, b'"', b'{', b'}', b'[', b'$', b'\\', b'/', b':', b'#', b'\n', 0xC3, 0xFF] {
            let mut text = SAMPLE.to_vec();
            text[at] = b;
            for o in [Options::default(), Options::default().with_language("polish").with_duplicate_tokens_fail(true)] {
                let _ = timed(&text, &o, &format!("byte {at} = {b:#04x}"));
            }
        }
    }
}

#[test]
fn random_bytes_are_handled() {
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let alphabet = b"\"{}[]$!&|()\\/:# \t\r\nabn0\xC3\xA9\xFF";
    for case in 0..2000 {
        let len = (next() % 200) as usize;
        let mut text = vec![b'"'];
        text.extend((0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]));
        let _ = timed(&text, &Options::default(), &format!("random {case}"));
        let _ = timed(&utf16(&text), &Options::default(), &format!("random utf16 {case}"));
    }
}

#[test]
fn size_is_bounded() {
    let o = Options::default().with_max_len(10);
    assert!(matches!(LocFile::parse(b"\"lang\" { \"Tokens\" { } }", &o), Err(Error::TooLarge { max: 10, .. })));
    let huge = format!("\"lang\" {{ \"Tokens\" {{ \"k\" \"{}\" }} }}", "x".repeat(1 << 20));
    let f = timed(huge.as_bytes(), &Options::default(), "one huge value").unwrap();
    assert_eq!(f.get("k").map(|v| v.len()), Some(24575));
    let many = format!("\"lang\" {{ \"Tokens\" {{ {} }} }}", (0..100_000).map(|i| format!("\"k{i}\" \"v\" ")).collect::<String>());
    assert_eq!(timed(many.as_bytes(), &Options::default(), "many pairs").unwrap().tokens().count(), 100_000);
}
