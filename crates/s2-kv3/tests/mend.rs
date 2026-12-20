//! Lenient reads, empty typed arrays and writing a block back as it was.

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use s2_kv3::{decode, decode_with, mended, Compression, DecodeOptions, Document, Error, Guid, Header, Node, Typed, Val, Value, Version, WireType};

fn n(ty: WireType, value: Val) -> Node {
    Node::new(ty, value)
}

fn typed(ty: WireType, elem: WireType, items: Vec<Val>) -> Node {
    n(ty, Val::Typed(Typed { elem, flag: None, items }))
}

fn header(version: Version, compression: Compression) -> Header {
    Header { version, format: Guid::GENERIC, compression, dict_id: 0 }
}

fn object(members: Vec<(&str, Node)>) -> Node {
    n(WireType::Object, Val::Object(members.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()))
}

const LZ4: Compression = Compression::Lz4 { frame_size: 16384 };

// `{ a = [true; 1] }` with its count zeroed: the only byte that differs from two items.
fn empty_block(version: Version, ty: WireType) -> (Vec<u8>, Vec<u8>) {
    let block =
        |count| Document::new(header(version, Compression::None), object(vec![("a", typed(ty, WireType::True, vec![Val::None; count]))])).encode().unwrap();
    let (one, two) = (block(1), block(2));
    let at: Vec<usize> = (0..one.len()).filter(|&i| one[i] != two[i]).collect();
    assert_eq!(at.len(), 1, "{version:?}");
    let mut empty = one.clone();
    empty[at[0]] = 0;
    (one, empty)
}

#[test]
fn lenient_reads_empty_typed_arrays_with_the_given_limit() {
    assert_eq!(DecodeOptions::lenient(Some(7)), DecodeOptions { max_heap_bytes: Some(7), keep_empty_typed: true });
    let (_, empty) = empty_block(Version::V5, WireType::ArrayTypedAux);
    assert!(matches!(decode(&empty), Err(Error::EmptyTypedArray)));
    assert!(decode_with(&empty, DecodeOptions::lenient(None)).unwrap().has_empty_typed());
    assert!(matches!(decode_with(&empty, DecodeOptions::lenient(Some(16))), Err(Error::TooLarge { .. })));
}

#[test]
fn has_empty_typed_looks_through_arrays_objects_and_typed_items() {
    use WireType as T;
    let empty = || typed(T::ArrayTypedByteLength, T::Int32, vec![]);
    let full = || typed(T::ArrayTypedByteLength, T::Int32, vec![Val::Int(1)]);
    let doc = |root| Document::new(header(Version::V4, Compression::None), root);
    for root in [
        object(vec![("a", empty())]),
        n(T::Array, Val::Array(vec![object(vec![("b", empty())])])),
        object(vec![("c", typed(T::ArrayTypedByteLength, T::Object, vec![Val::Object(vec![("x".into(), empty())])]))]),
        object(vec![("d", typed(T::ArrayTypedByteLength, T::ArrayTypedByteLength, vec![Val::Typed(Typed { elem: T::Int32, flag: None, items: vec![] })]))]),
    ] {
        assert!(doc(root).has_empty_typed());
    }
    assert!(!doc(object(vec![("a", full()), ("b", n(T::Array, Val::Array(vec![])))])).has_empty_typed());
}

#[test]
fn has_empty_typed_stops_below_the_depth_limit() {
    let mut root = typed(WireType::ArrayTypedByteLength, WireType::Int32, vec![]);
    for _ in 0..200 {
        root = n(WireType::Array, Val::Array(vec![root]));
    }
    assert!(!Document::new(header(Version::V4, Compression::None), root).has_empty_typed());
}

#[test]
fn has_empty_typed_finds_the_deepest_array_a_block_can_hold() {
    let doc = |wrap: usize| {
        let mut root = typed(WireType::ArrayTypedByteLength, WireType::Int32, vec![]);
        for _ in 0..wrap {
            root = n(WireType::Array, Val::Array(vec![root]));
        }
        Document::new(header(Version::V4, Compression::None), root)
    };
    // The typed array sits `wrap` arrays down; decode accepts up to MAX_DEPTH - 1.
    assert!(doc(s2_kv3::MAX_DEPTH - 1).has_empty_typed());
    assert!(!doc(s2_kv3::MAX_DEPTH).has_empty_typed());
}

#[test]
fn encode_kept_keeps_version_and_compression_and_moves_to_v5_only_when_it_must() {
    let plain = Document::new(header(Version::V4, LZ4), object(vec![("a", n(WireType::Int32, Val::Int(3)))]));
    assert_eq!(plain.encode_kept(None).unwrap(), plain.encode().unwrap());
    let none = decode(&plain.encode_kept(Some(Compression::None)).unwrap()).unwrap();
    assert_eq!((none.header.version, none.header.compression), (Version::V4, Compression::None));
    let v5_only = Document::new(header(Version::V4, LZ4), object(vec![("a", n(WireType::UInt32One, Val::None))]));
    assert!(matches!(v5_only.encode(), Err(Error::NotInVersion { .. })));
    let up = decode(&v5_only.encode_kept(None).unwrap()).unwrap();
    assert_eq!((up.header.version, up.header.compression), (Version::V5, LZ4));
    assert_eq!(up.root, v5_only.root);
    let empty = Document::new(header(Version::V5, LZ4), object(vec![("a", typed(WireType::ArrayTypedAux, WireType::True, vec![]))]));
    assert!(matches!(empty.encode_kept(None), Err(Error::EmptyTypedArray)));
}

#[test]
fn mended_repairs_only_blocks_with_an_empty_typed_array() {
    for (version, ty) in [(Version::V5, WireType::ArrayTypedAux), (Version::V4, WireType::ArrayTypedByteLength)] {
        let (one, empty) = empty_block(version, ty);
        assert_eq!(mended(&one).unwrap(), None);
        let fixed = decode(&mended(&empty).unwrap().unwrap()).unwrap();
        assert_eq!(fixed.header, decode(&one).unwrap().header);
        assert_eq!(fixed.to_value().get("a"), Some(&Value::Array(Vec::new())));
        assert!(!fixed.has_empty_typed());
    }
    assert!(matches!(mended(&[0u8; 8]), Err(Error::Truncated { .. }) | Err(Error::BadMagic(_))));
}
