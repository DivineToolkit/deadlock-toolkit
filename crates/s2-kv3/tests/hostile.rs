//! Malformed blocks return errors: no panic, no hang, no huge allocation.

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

use s2_kv3::{decode, Compression, Document, Error, Flag, Guid, Header, Node, Result, Typed, Val, Version, WireType, MAX_DEPTH};

const LIMIT: Duration = Duration::from_secs(2);

/// Decodes without a panic and within the time bound.
fn timed(block: &[u8], case: &str) -> Result<Document> {
    let start = Instant::now();
    let r = catch_unwind(AssertUnwindSafe(|| decode(block))).unwrap_or_else(|_| panic!("decode panicked: {case}"));
    assert!(start.elapsed() < LIMIT, "decode took {:?}: {case}", start.elapsed());
    r
}

fn doc(version: Version, compression: Compression, root: Node) -> Document {
    Document::new(Header { version, format: Guid::GENERIC, compression, dict_id: 0 }, root)
}

fn small(version: Version, compression: Compression) -> Vec<u8> {
    let root = Node::new(
        WireType::Object,
        Val::Object(vec![
            ("a".into(), Node::new(WireType::Int32, Val::Int(7))),
            ("b".into(), Node { ty: WireType::String, flag: Some(Flag::Resource), value: Val::String("x.vmat".into()) }),
            ("c".into(), Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Double, flag: None, items: vec![Val::Double(0.5); 3] }))),
            ("d".into(), Node::new(WireType::Blob, Val::Blob(vec![1, 2, 3, 4, 5]))),
            ("e".into(), Node::new(WireType::Array, Val::Array(vec![Node::new(WireType::Int64One, Val::None)]))),
        ]),
    );
    doc(version, compression, root).encode().unwrap()
}

fn set_word(block: &mut [u8], index: usize, v: u32) {
    block[20 + 4 * index..24 + 4 * index].copy_from_slice(&v.to_le_bytes());
}

const ALL: [(Version, Compression); 6] = [
    (Version::V4, Compression::None),
    (Version::V4, Compression::Lz4 { frame_size: 16384 }),
    (Version::V4, Compression::Zstd),
    (Version::V5, Compression::None),
    (Version::V5, Compression::Lz4 { frame_size: 16384 }),
    (Version::V5, Compression::Zstd),
];

#[test]
fn every_truncation_is_an_error() {
    for (v, c) in ALL {
        let block = small(v, c);
        assert!(decode(&block).is_ok());
        for len in 0..block.len() {
            let case = format!("{v:?} {c:?} cut at {len} of {}", block.len());
            assert!(timed(&block[..len], &case).is_err(), "{case}");
        }
    }
}

#[test]
fn every_corrupted_byte_is_handled() {
    for (v, c) in ALL {
        let block = small(v, c);
        for at in 0..block.len() {
            for x in [0x00, 0x7F, 0xFF] {
                let mut b = block.clone();
                b[at] = x;
                let _ = timed(&b, &format!("{v:?} {c:?} byte {at} = {x:#04x}"));
            }
        }
    }
}

#[test]
fn inflated_counts_are_rejected_before_allocating() {
    let block = small(Version::V5, Compression::None);
    // String count, lane counts, object count, blob count, type stream length.
    for (word, value) in [(3, 0x3FFF_FFFF), (17, u32::MAX), (19, 0x4000_0000), (22, 0x4000_0000), (9, u32::MAX), (5, u32::MAX)] {
        let mut b = block.clone();
        set_word(&mut b, word, value);
        assert!(decode(&b).is_err(), "header word {word} = {value:#x}");
    }
    let mut b = block.clone();
    // The string count is the first u32 of the aux 4-byte lane, after the 1-byte lane (word 2).
    let at = 120 + (u32::from_le_bytes(b[28..32].try_into().unwrap()) as usize).next_multiple_of(4);
    b[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(decode(&b), Err(Error::TooLarge { what: "string count", .. })));
}

#[test]
fn huge_counts_of_constants_hit_the_value_budget() {
    let root = Node::new(WireType::ArrayTyped, Val::Typed(Typed { elem: WireType::True, flag: None, items: vec![Val::None; 2] }));
    let mut b = doc(Version::V4, Compression::None, root).encode().unwrap();
    // v4 buffer: string count then the typed count in the 4-byte lane.
    b[72 + 4..72 + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(timed(&b, "constants"), Err(Error::TooLarge { what: "decoded heap bytes", .. })));
}

#[test]
fn decompression_bombs_are_rejected() {
    let mut b = small(Version::V5, Compression::Lz4 { frame_size: 16384 });
    set_word(&mut b, 13, 1 << 30);
    assert!(matches!(decode(&b), Err(Error::TooLarge { .. })));
    let mut z = small(Version::V5, Compression::Zstd);
    set_word(&mut z, 15, 0x7FFF_FFFF);
    assert!(matches!(decode(&z), Err(Error::TooLarge { .. })));
    let mut blobs = small(Version::V5, Compression::Lz4 { frame_size: 16384 });
    set_word(&mut blobs, 10, 0x7FFF_FFFF);
    assert!(decode(&blobs).is_err());
}

/// `depth` containers of `kind` around one constant.
fn nested(kind: WireType, depth: usize) -> Node {
    let mut node = Node::new(WireType::Int64One, Val::None);
    for _ in 0..depth {
        node = match kind {
            WireType::Array => Node::new(kind, Val::Array(vec![node])),
            WireType::Object => Node::new(kind, Val::Object(vec![("k".into(), node)])),
            _ => Node::new(kind, Val::Typed(Typed { elem: node.ty, flag: None, items: vec![node.value] })),
        };
    }
    node
}

/// A v4 uncompressed block of `depth` nested arrays, written by hand so it can pass the limit.
fn nested_arrays_v4(depth: usize) -> Vec<u8> {
    let mut buf: Vec<u8> = 0u32.to_le_bytes().to_vec();
    (0..depth).for_each(|_| buf.extend_from_slice(&1u32.to_le_bytes()));
    // The empty 8-byte lane is still aligned.
    buf.resize(buf.len().next_multiple_of(8), 0);
    buf.extend(std::iter::repeat_n(WireType::Array.code(), depth));
    buf.push(WireType::Int64One.code());
    buf.extend_from_slice(&[0x00, 0xDD, 0xEE, 0xFF]);
    let len = buf.len() as u32;
    let words = [0, 0, 0, depth as u32 + 1, 0, depth as u32 + 1, (depth as u32).min(0xFFFF) << 16, len, len, 0, 0, 0, 0];
    let mut out = vec![4, 0x33, 0x56, 0x4B];
    out.extend_from_slice(&Guid::GENERIC.0);
    words.iter().for_each(|w| out.extend_from_slice(&w.to_le_bytes()));
    out.extend_from_slice(&buf);
    out
}

#[test]
fn nesting_is_limited_in_decode_and_encode() {
    assert!(timed(&nested_arrays_v4(MAX_DEPTH), "at the limit").is_ok());
    assert!(matches!(timed(&nested_arrays_v4(MAX_DEPTH + 1), "past the limit"), Err(Error::TooDeep(MAX_DEPTH))));
    for kind in [WireType::Array, WireType::Object, WireType::ArrayTypedByteLength] {
        let d = doc(Version::V5, Compression::None, nested(kind, MAX_DEPTH + 1));
        assert!(matches!(d.encode(), Err(Error::TooDeep(MAX_DEPTH))), "{kind:?}");
    }
}

#[test]
fn the_depth_limit_fits_a_1_mib_stack() {
    let run = || {
        for kind in [WireType::Array, WireType::Object, WireType::ArrayTypedByteLength] {
            let d = doc(Version::V5, Compression::None, nested(kind, MAX_DEPTH));
            let b = d.encode().unwrap();
            assert!(decode(&b).unwrap().root == d.root, "{kind:?}");
        }
        assert!(decode(&nested_arrays_v4(MAX_DEPTH)).is_ok());
        assert!(matches!(decode(&nested_arrays_v4(MAX_DEPTH + 1)), Err(Error::TooDeep(_))));
    };
    std::thread::Builder::new().stack_size(1 << 20).spawn(run).unwrap().join().unwrap();
}

#[test]
fn nul_bytes_in_strings_are_refused_by_encode() {
    let member =
        |name: &str, value: &str| Node::new(WireType::Object, Val::Object(vec![(name.into(), Node::new(WireType::String, Val::String(value.into())))]));
    for v in [Version::V4, Version::V5] {
        let name = doc(v, Compression::None, member("a\0zz", "x"));
        assert!(matches!(name.encode(), Err(Error::NulInString { what: "member name" })), "{v:?}");
        let value = doc(v, Compression::None, member("a", "x\0"));
        assert!(matches!(value.encode(), Err(Error::NulInString { what: "string value" })), "{v:?}");
        let items = Typed { elem: WireType::String, flag: None, items: vec![Val::String("\0".into())] };
        let typed = doc(v, Compression::None, Node::new(WireType::ArrayTypedByteLength, Val::Typed(items)));
        assert!(matches!(typed.encode(), Err(Error::NulInString { what: "string value" })), "{v:?}");
        let mut table = doc(v, Compression::None, member("a", "x"));
        table.strings = vec!["a".to_string(), "b\0c".to_string()].into();
        assert!(matches!(table.encode(), Err(Error::NulInString { what: "string table entry" })), "{v:?}");
    }
}

#[test]
fn a_flag_on_the_wrong_type_is_rejected() {
    let mut b = small(Version::V4, Compression::None);
    let at = b.windows(2).rposition(|w| w == [0x86, 0x01]).unwrap();
    b[at] = 0x80 | WireType::Int32.code();
    assert!(matches!(decode(&b), Err(Error::FlagOnType { flag: Flag::Resource, ty: WireType::Int32 })));
    b[at] = 0x86;
    b[at + 1] = 8;
    assert!(matches!(decode(&b), Err(Error::BadFlag(8))));
}

#[test]
fn an_empty_typed_array_is_rejected() {
    let root = Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Int32, flag: None, items: vec![Val::Int(5)] }));
    let mut b = doc(Version::V4, Compression::None, root.clone()).encode().unwrap();
    // v4 buffer starts with the 1-byte lane: the count.
    assert_eq!(b[72], 1);
    b[72] = 0;
    assert!(matches!(decode(&b), Err(Error::EmptyTypedArray)));
    let empty = Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Int32, flag: None, items: Vec::new() }));
    assert!(matches!(doc(Version::V4, Compression::None, empty).encode(), Err(Error::EmptyTypedArray)));
}

#[test]
fn bit_0x40_skips_one_byte_like_the_loader() {
    let root = Node::new(WireType::Object, Val::Object(vec![("a".into(), Node::new(WireType::Int64One, Val::None))]));
    let d = doc(Version::V5, Compression::None, root);
    let b = d.encode().unwrap();
    // v5 uncompressed: buffer 2 is object lengths, then types [9, 16], then the trailer.
    let types = b.windows(6).position(|w| w == [9, 16, 0x00, 0xDD, 0xEE, 0xFF]).unwrap();
    let mut x = b[..types].to_vec();
    x.extend_from_slice(&[9, 16 | 0x40, 0xAB]);
    x.extend_from_slice(&b[types + 2..]);
    let word = |b: &[u8], i: usize| u32::from_le_bytes(b[20 + 4 * i..24 + 4 * i].try_into().unwrap());
    for i in [5, 7, 8, 15] {
        let v = word(&x, i) + 1;
        set_word(&mut x, i, v);
    }
    assert_eq!(decode(&x).unwrap(), d.encode().map(|b| decode(&b).unwrap()).unwrap());
}

#[test]
fn old_versions_and_other_magics_are_typed_errors() {
    assert!(matches!(decode(b"\x03\x33\x56\x4B"), Err(Error::UnsupportedVersion(0x4B56_3303))));
    assert!(matches!(decode(b"VKV\x03"), Err(Error::UnsupportedVersion(_))));
    assert!(matches!(decode(b"DXBC"), Err(Error::BadMagic(_))));
    assert!(matches!(decode(b""), Err(Error::Truncated { len: 0, need: 4 })));
}
