//! Small hostile blocks against the decode budget: each fails fast with a typed error.

use std::time::{Duration, Instant};

use crate::budget::{Budget, FLOOR, MAX, PER_INPUT_BYTE};
use crate::error::{Error, Result};
use crate::header::*;
use crate::read::{decode_in, decode_with, payload_with, DecodeOptions};
use crate::types::{Compression, Document, Guid, Header, Node, Strings, Typed, Val, Version, WireType};
use crate::{lz4, zstd};

const LIMIT: Duration = Duration::from_secs(2);

fn header(version: Version, compression: Compression) -> Header {
    Header { version, format: Guid::GENERIC, compression, dict_id: 0 }
}

fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[20 + 4 * i..24 + 4 * i].try_into().unwrap())
}

fn set_word(b: &mut [u8], i: usize, v: u32) {
    b[20 + 4 * i..24 + 4 * i].copy_from_slice(&v.to_le_bytes());
}

/// Decodes against the block's own budget, within the time bound; returns the charged total too.
fn decode_timed(block: &[u8]) -> (Result<Document>, u64) {
    let mut budget = Budget::for_block(block.len());
    let start = Instant::now();
    let r = decode_in(block, &mut budget);
    assert!(start.elapsed() < LIMIT, "decode took {:?}", start.elapsed());
    assert!(budget.used() <= budget.limit(), "charged {} of {}", budget.used(), budget.limit());
    (r, budget.used())
}

fn assert_heap_error(block: &[u8]) {
    let limit = Budget::for_block(block.len()).limit();
    match decode_timed(block).0 {
        Err(Error::TooLarge { what: "decoded heap bytes", limit: l, .. }) => assert_eq!(l, limit),
        other => panic!("expected the heap budget error, got {other:?}"),
    }
}

/// A v4 uncompressed block's buffer recompressed with LZ4 (method 1) or ZSTD (method 2).
fn rewrap_v4(b: &[u8], method: u32) -> Vec<u8> {
    let body = &b[72..72 + word(b, UNC_TOTAL) as usize];
    let c = if method == 1 { lz4::compress(body).unwrap() } else { zstd::Encoder::new(body.len()).unwrap().buffer(body).unwrap() };
    let mut out = b[..72].to_vec();
    set_word(&mut out, METHOD, method);
    set_word(&mut out, DICT_FRAME, if method == 1 { 16384 << 16 } else { 0 });
    set_word(&mut out, COMP_TOTAL, c.len() as u32);
    out.extend_from_slice(&c);
    out
}

/// A typed array of `true` whose count is set to `count`, padded by an unused string of `filler` bytes.
fn constants(filler: usize, count: u32) -> Vec<u8> {
    let root = Node::new(WireType::ArrayTyped, Val::Typed(Typed { elem: WireType::True, flag: None, items: vec![Val::None; 2] }));
    let mut d = Document::new(header(Version::V4, Compression::None), root);
    d.strings = Strings::from(vec!["a".repeat(filler)]);
    let mut b = d.encode().unwrap();
    // v4 4-byte lane: string count, then the typed count.
    b[76..80].copy_from_slice(&count.to_le_bytes());
    b
}

/// The count the old values-per-byte budget allowed for this block.
fn old_value_budget(b: &[u8]) -> u32 {
    (word(b, UNC_TOTAL) as usize * 64 + 0x1_0000 - 1) as u32
}

#[test]
fn constants_padded_by_a_compressible_string_hit_the_budget() {
    for (filler, method) in [(2_000_000, 2), (8_000_000, 2), (2_000_000, 1)] {
        let b = constants(filler, 2);
        let b = constants(filler, old_value_budget(&b));
        let b = rewrap_v4(&b, method);
        assert!(b.len() < 10_000, "{} bytes", b.len());
        assert_heap_error(&b);
    }
}

#[test]
fn a_table_of_empty_strings_hits_the_budget() {
    let x = 1_000_000;
    let mut b = constants(x, 2);
    let start = b.windows(16).position(|w| w == [b'a'; 16]).unwrap();
    b[start..start + x].fill(0);
    b[72..76].copy_from_slice(&((x + 1) as u32).to_le_bytes());
    let b = rewrap_v4(&b, 2);
    assert!(b.len() < 300, "{} bytes", b.len());
    assert_heap_error(&b);
}

#[test]
fn one_long_string_referenced_many_times_hits_the_budget() {
    let n = 16_000;
    let items = vec![Val::String("b".into()); n];
    let mut d =
        Document::new(header(Version::V4, Compression::None), Node::new(WireType::ArrayTyped, Val::Typed(Typed { elem: WireType::String, flag: None, items })));
    d.strings = Strings::from(vec!["a".repeat(65536), "b".into()]);
    let mut b = d.encode().unwrap();
    for i in 0..n {
        let at = 72 + 8 + 4 * i;
        b[at..at + 4].copy_from_slice(&0u32.to_le_bytes());
    }
    let b = rewrap_v4(&b, 1);
    assert!(b.len() < 1000, "{} bytes", b.len());
    assert_heap_error(&b);
}

/// A v5 ZSTD block whose buffer 1 is ~100 KB of incompressible text.
fn zstd_text() -> Vec<u8> {
    let mut s = String::new();
    let mut r = 0x1234_5678u32;
    for _ in 0..100_000 {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        s.push((b'a' + (r % 26) as u8) as char);
    }
    let mut d = Document::new(header(Version::V5, Compression::Zstd), Node::new(WireType::Null, Val::None));
    d.strings = Strings::from(vec![s]);
    d.encode().unwrap()
}

#[test]
fn a_zstd_size_past_the_budget_is_refused_before_allocating() {
    let mut b = zstd_text();
    let c1 = u64::from(word(&b, COMP1));
    set_word(&mut b, UNC1, (c1 * 32768 + 0x2_0000).min(u64::from(u32::MAX)) as u32);
    assert_heap_error(&b);
}

#[test]
fn a_zstd_size_unlike_the_frame_header_is_refused() {
    let mut b = zstd_text();
    let unc1 = word(&b, UNC1);
    set_word(&mut b, UNC1, unc1 + 1);
    assert!(matches!(decode_timed(&b).0, Err(Error::DecompressedSize { what: "buffer 1", got, want }) if got == u64::from(unc1) && want == got + 1));
}

/// v4 LZ4 with one blob declared `size` bytes, a list of `list` zero bytes of chunk sizes and a frame of `frame`.
fn lz4_blob(size: u32, list: usize, frame: u16) -> Vec<u8> {
    let b = Document::new(header(Version::V4, Compression::None), Node::new(WireType::Blob, Val::Blob(vec![1]))).encode().unwrap();
    let mut buf = b[72..72 + word(&b, UNC_TOTAL) as usize].to_vec();
    let n = buf.len();
    buf[n - 8..n - 4].copy_from_slice(&size.to_le_bytes());
    buf.extend(std::iter::repeat_n(0, list));
    let c = lz4::compress(&buf).unwrap();
    let mut out = b[..72].to_vec();
    set_word(&mut out, METHOD, 1);
    set_word(&mut out, DICT_FRAME, u32::from(frame) << 16);
    set_word(&mut out, UNC_TOTAL, buf.len() as u32);
    set_word(&mut out, COMP_TOTAL, c.len() as u32);
    set_word(&mut out, BLOB_TOTAL, size);
    out.extend_from_slice(&c);
    out.extend_from_slice(&[0u8; 16]);
    out
}

#[test]
fn a_4_gb_lz4_blob_total_hits_the_budget() {
    let b = lz4_blob(u32::MAX, 131_080, 65535);
    assert!(b.len() < 1000, "{} bytes", b.len());
    assert_heap_error(&b);
}

#[test]
fn the_lz4_blob_total_is_bounded_by_its_chunk_list() {
    // Two chunk sizes of at most 16384 bytes each.
    let at = lz4_blob(32768, 4, 16384);
    assert!(matches!(decode_timed(&at).0, Err(Error::Decompress { what: "blob chunk" })));
    let over = lz4_blob(32769, 4, 16384);
    assert!(matches!(decode_timed(&over).0, Err(Error::TooLarge { what: "blob bytes", value: 32769, limit: 32768 })));
}

#[test]
fn the_lz4_buffer_ratio_is_the_limit() {
    let b = rewrap_v4(&constants(10, 2), 1);
    let comp = u64::from(word(&b, COMP_TOTAL));
    let mut at = b.clone();
    set_word(&mut at, UNC_TOTAL, (comp * 255 + 64) as u32);
    assert!(matches!(decode_timed(&at).0, Err(Error::DecompressedSize { what: "buffer", .. })));
    let mut over = b.clone();
    set_word(&mut over, UNC_TOTAL, (comp * 255 + 65) as u32);
    assert!(matches!(decode_timed(&over).0, Err(Error::TooLarge { what: "buffer", .. })));
}

#[test]
fn constants_just_under_the_budget_decode_and_just_over_fail() {
    let probe = constants(10, 2);
    let base = decode_timed(&probe).1 - 2 * std::mem::size_of::<Val>() as u64;
    let limit = Budget::for_block(probe.len()).limit();
    let fit = ((limit - base) / std::mem::size_of::<Val>() as u64) as u32;
    let (ok, used) = decode_timed(&constants(10, fit));
    assert!(ok.is_ok(), "{ok:?}");
    assert!(limit - used < std::mem::size_of::<Val>() as u64);
    assert_heap_error(&constants(10, fit + 1));
}

#[test]
fn the_budget_follows_the_input_length() {
    assert_eq!(Budget::for_block(0).limit(), FLOOR);
    assert_eq!(Budget::for_block(1000).limit(), FLOOR + 1000 * PER_INPUT_BYTE);
    assert_eq!(Budget::for_block(usize::MAX).limit(), MAX);
    let mut b = Budget::with_limit(10);
    b.charge(10).unwrap();
    assert!(matches!(b.charge(1), Err(Error::TooLarge { what: "decoded heap bytes", value: 11, limit: 10 })));
    assert_eq!(b.used(), 10);
}

#[test]
fn the_string_count_is_bounded_by_the_table_bytes() {
    let b = constants(10, 2);
    // Table region: 10 letters and a NUL, then the type bytes.
    let region = word(&b, TYPES);
    let mut at = b.clone();
    at[72..76].copy_from_slice(&region.to_le_bytes());
    assert!(!matches!(decode_timed(&at).0, Err(Error::TooLarge { .. }) | Ok(_)));
    let mut over = b;
    over[72..76].copy_from_slice(&(region + 1).to_le_bytes());
    assert!(matches!(decode_timed(&over).0, Err(Error::TooLarge { what: "string count", .. })));
}

fn sample(version: Version, compression: Compression) -> Vec<u8> {
    let blob = Node::new(WireType::Blob, Val::Blob((0..5000u32).map(|i| (i % 251) as u8).collect()));
    let name = |n: &str| (n.to_owned(), Node::new(WireType::String, Val::String(n.repeat(40))));
    let root = Node::new(WireType::Object, Val::Object(vec![name("alpha"), name("beta"), ("data".into(), blob)]));
    Document::new(header(version, compression), root).encode().unwrap()
}

#[test]
fn the_default_cap_is_256_mib() {
    assert_eq!(MAX, 256 << 20);
    assert_eq!(crate::DEFAULT_MAX_HEAP, 256 << 20);
    assert_eq!(Budget::for_block(usize::MAX).limit(), 256 << 20);
    assert_eq!(Budget::for_block(300_000).limit(), 256 << 20);
}

#[test]
fn a_decode_fits_the_limit_it_needs_and_not_one_byte_less() {
    for version in [Version::V4, Version::V5] {
        for compression in [Compression::None, Compression::Lz4 { frame_size: 16384 }, Compression::Zstd] {
            let block = sample(version, compression);
            let mut budget = Budget::for_block(block.len());
            let doc = decode_in(&block, &mut budget).unwrap();
            let need = budget.used();
            let with = |n: u64| decode_with(&block, DecodeOptions { max_heap_bytes: Some(n), ..Default::default() });
            assert_eq!(with(need).unwrap(), doc, "{version:?} {compression:?}");
            match with(need - 1) {
                Err(Error::TooLarge { what: "decoded heap bytes", limit, .. }) => assert_eq!(limit, need - 1),
                other => panic!("expected the heap error, got {:?}", other.map(|_| ())),
            }
            assert!(matches!(with(0), Err(Error::TooLarge { limit: 0, .. })));
            assert_eq!(decode_with(&block, DecodeOptions::default()).unwrap(), doc);
        }
    }
}

#[test]
fn a_payload_takes_the_same_limit() {
    let block = sample(Version::V5, Compression::Lz4 { frame_size: 16384 });
    let mut budget = Budget::for_block(block.len());
    crate::read::unpack(&block, &mut budget).unwrap();
    let need = budget.used();
    let with = |n: u64| payload_with(&block, DecodeOptions { max_heap_bytes: Some(n), ..Default::default() });
    assert_eq!(with(need).unwrap(), crate::payload(&block).unwrap());
    assert!(matches!(with(need - 1), Err(Error::TooLarge { what: "decoded heap bytes", limit, .. }) if limit == need - 1));
}

/// A root typed array of `true` whose count byte is zeroed.
fn empty_typed_block(version: Version) -> Vec<u8> {
    let ty = if version == Version::V5 { WireType::ArrayTypedAux } else { WireType::ArrayTypedByteLength };
    let build = |count: usize| {
        let node = Node::new(ty, Val::Typed(Typed { elem: WireType::True, flag: None, items: vec![Val::None; count] }));
        Document::new(header(version, Compression::None), node).encode().unwrap()
    };
    let (one, two) = (build(1), build(2));
    let at: Vec<usize> = (0..one.len()).filter(|&i| one[i] != two[i]).collect();
    assert_eq!(at.len(), 1);
    let mut empty = one;
    empty[at[0]] = 0;
    empty
}

#[test]
fn an_accepted_empty_typed_array_is_charged_and_still_bound_by_depth() {
    let on = DecodeOptions { keep_empty_typed: true, ..Default::default() };
    for version in [Version::V4, Version::V5] {
        let block = empty_typed_block(version);
        assert!(matches!(decode_with(&block, DecodeOptions::default()), Err(Error::EmptyTypedArray)));
        let mut budget = Budget::for_block(block.len());
        crate::read::decode_opts(&block, &mut budget, true).unwrap();
        let need = budget.used();
        assert!(need > 0);
        assert!(decode_with(&block, DecodeOptions { max_heap_bytes: Some(need), ..on }).is_ok());
        assert!(matches!(decode_with(&block, DecodeOptions { max_heap_bytes: Some(need - 1), ..on }), Err(Error::TooLarge { .. })));
    }
    // The typed array sits at depth `wrap`: the last depth that passes is MAX_DEPTH - 1.
    assert!(decode_with(&deep_empty_typed_v4(crate::MAX_DEPTH - 1), on).is_ok());
    assert!(matches!(decode_with(&deep_empty_typed_v4(crate::MAX_DEPTH), on), Err(Error::TooDeep(_))));
}

/// A v4 uncompressed block of `wrap` nested arrays around an empty typed array, written by hand so it can pass the limit.
fn deep_empty_typed_v4(wrap: usize) -> Vec<u8> {
    let mut buf = vec![0u8; 4];
    buf.extend_from_slice(&0u32.to_le_bytes());
    (0..wrap).for_each(|_| buf.extend_from_slice(&1u32.to_le_bytes()));
    buf.resize(buf.len().next_multiple_of(8), 0);
    buf.extend(std::iter::repeat_n(WireType::Array.code(), wrap));
    buf.extend_from_slice(&[WireType::ArrayTypedByteLength.code(), WireType::True.code()]);
    buf.extend_from_slice(&[0x00, 0xDD, 0xEE, 0xFF]);
    let (len, types) = (buf.len() as u32, wrap as u32 + 2);
    let mut words = [0u32; 13];
    (words[B1], words[B4], words[TYPES], words[UNC_TOTAL], words[COMP_TOTAL]) = (1, wrap as u32 + 1, types, len, len);
    words[DICT_FRAME] = (wrap as u32).min(0xFFFF) << 16;
    let mut out = vec![4, 0x33, 0x56, 0x4B];
    out.extend_from_slice(&Guid::GENERIC.0);
    words.iter().for_each(|w| out.extend_from_slice(&w.to_le_bytes()));
    out.extend_from_slice(&buf);
    out
}
