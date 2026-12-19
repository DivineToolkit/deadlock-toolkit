//! Reads and edits by path.

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use s2_kv3::patch::{set_numbers, Skip};
use s2_kv3::{decode, Compression, Document, EditError, Flag, Guid, Header, Node, Number, Path, Typed, Val, Value, Version, WireType};

fn p(s: &str) -> Path {
    s.parse().unwrap()
}

fn n(ty: WireType, value: Val) -> Node {
    Node::new(ty, value)
}

fn typed(ty: WireType, elem: WireType, items: Vec<Val>) -> Node {
    n(ty, Val::Typed(Typed { elem, flag: None, items }))
}

fn particle(version: Version) -> Document {
    use WireType as T;
    let op = |r: f32| Val::Object(vec![("m_flRadius".into(), n(T::Float, Val::Float(r))), ("m_nCount".into(), n(T::Int16, Val::Int(4)))]);
    let root = n(
        T::Object,
        Val::Object(vec![
            ("m_Operators".into(), typed(T::ArrayTypedByteLength, T::Object, vec![op(1.0), op(2.0)])),
            ("m_Color".into(), typed(T::ArrayTypedByteLength, T::Int32, vec![Val::Int(255), Val::Int(128), Val::Int(0)])),
            ("m_flScale".into(), n(T::DoubleOne, Val::None)),
            ("m_nSeed".into(), n(T::Int64Zero, Val::None)),
            ("m_nMask".into(), n(T::UInt32, Val::UInt(7))),
            ("m_bOn".into(), n(T::True, Val::None)),
            ("m_Mat".into(), Node { ty: T::String, flag: Some(Flag::Resource), value: Val::String("a.vmat".into()) }),
            ("m_Tags".into(), typed(T::ArrayTypedByteLength, T::String, vec![Val::String("x".into())])),
            ("m_Children".into(), n(T::Array, Val::Array(vec![n(T::Int32, Val::Int(9))]))),
        ]),
    );
    Document::new(Header { version, format: Guid::GENERIC, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 }, root)
}

#[test]
fn get_walks_objects_arrays_and_typed_items() {
    let d = particle(Version::V5);
    let r = d.get(&p("m_Operators[1].m_flRadius")).unwrap();
    assert_eq!((r.ty, r.as_f64()), (WireType::Float, Some(2.0)));
    let c = d.get(&p("m_Color[1]")).unwrap();
    assert_eq!((c.ty, c.as_i64()), (WireType::Int32, Some(128)));
    assert_eq!(d.get(&p("m_flScale")).unwrap().as_f64(), Some(1.0));
    let m = d.get(&p("m_Mat")).unwrap();
    assert_eq!((m.as_str(), m.flag), (Some("a.vmat"), Some(Flag::Resource)));
    assert_eq!(d.get(&p("m_Children[0]")).unwrap().to_value(), Value::Int(9));
    assert!(d.get(&p("m_Operators[2]")).is_none());
    assert!(d.get(&p("m_Nope")).is_none());
}

#[test]
fn set_number_keeps_width_and_widens_only_when_needed() {
    let mut d = particle(Version::V5);
    d.set_number(&p("m_Operators[0].m_nCount"), 300.into()).unwrap();
    assert_eq!(d.get(&p("m_Operators[0].m_nCount")).unwrap().ty, WireType::Int16);
    d.set_number(&p("m_Operators[0].m_nCount"), 70000.into()).unwrap();
    let r = d.get(&p("m_Operators[0].m_nCount")).unwrap();
    assert_eq!((r.ty, r.as_i64()), (WireType::Int32, Some(70000)));
    d.set_number(&p("m_Operators[1].m_flRadius"), 0.1f64.into()).unwrap();
    assert_eq!(d.get(&p("m_Operators[1].m_flRadius")).unwrap().value, &Val::Float(0.1));
    d.set_number(&p("m_nMask"), 2.0f64.into()).unwrap();
    assert_eq!(d.get(&p("m_nMask")).unwrap().value, &Val::UInt(2));
}

#[test]
fn constants_change_code_like_the_saver() {
    let mut d = particle(Version::V5);
    d.set_number(&p("m_flScale"), 0.0f64.into()).unwrap();
    assert_eq!(d.get(&p("m_flScale")).unwrap().ty, WireType::DoubleZero);
    d.set_number(&p("m_flScale"), 0.5f64.into()).unwrap();
    assert_eq!(d.get(&p("m_flScale")).unwrap().ty, WireType::Double);
    // Once it holds a value, the node keeps its width.
    d.set_number(&p("m_flScale"), 1.0f64.into()).unwrap();
    assert_eq!(d.get(&p("m_flScale")).unwrap().ty, WireType::Double);
    d.set_number(&p("m_nSeed"), 1.into()).unwrap();
    assert_eq!(d.get(&p("m_nSeed")).unwrap().ty, WireType::Int64One);
    d.set_number(&p("m_nSeed"), (-5).into()).unwrap();
    assert_eq!(d.get(&p("m_nSeed")).unwrap().ty, WireType::Int32);
    let back = decode(&d.encode().unwrap()).unwrap();
    assert_eq!(back.get(&p("m_nSeed")).unwrap().as_i64(), Some(-5));
}

#[test]
fn a_typed_item_that_does_not_fit_widens_the_whole_array() {
    let mut d = particle(Version::V5);
    d.set_number(&p("m_Color[2]"), 64.into()).unwrap();
    d.set_number(&p("m_Color[0]"), (1i64 << 40).into()).unwrap();
    let Some(Val::Typed(t)) = d.get(&p("m_Color")).map(|r| r.value) else { panic!() };
    assert_eq!(t.elem, WireType::Int64);
    assert_eq!(t.items, vec![Val::Int(1 << 40), Val::Int(128), Val::Int(64)]);
}

#[test]
fn edits_that_cannot_apply_say_why() {
    let mut d = particle(Version::V5);
    assert!(matches!(d.set_number(&p("m_bOn"), 1.into()), Err(EditError::NotANumber { ty: WireType::True, .. })));
    assert!(matches!(d.set_number(&p("m_nMask"), (-1).into()), Err(EditError::Lossy { ty: WireType::UInt32, .. })));
    assert!(matches!(d.set_number(&p("m_Color[0]"), 0.5f64.into()), Err(EditError::Lossy { .. })));
    assert!(matches!(d.set_number(&p("m_Zip"), 1.into()), Err(EditError::NotFound { .. })));
    assert!(matches!(d.set_str(&p("m_nMask"), "x"), Err(EditError::NotAString { ty: WireType::UInt32, .. })));
    assert!(matches!(d.insert(&p("m_nMask"), 0, n(WireType::Null, Val::None)), Err(EditError::NotAnArray { .. })));
    assert!(matches!(d.remove(&p("m_Color"), 3), Err(EditError::Index { index: 3, len: 3, .. })));
}

#[test]
fn set_str_keeps_the_flag() {
    let mut d = particle(Version::V4);
    d.set_str(&p("m_Mat"), "b.vmat").unwrap();
    d.set_str(&p("m_Tags[0]"), "y").unwrap();
    let back = decode(&d.encode().unwrap()).unwrap();
    let m = back.get(&p("m_Mat")).unwrap();
    assert_eq!((m.as_str(), m.flag), (Some("b.vmat"), Some(Flag::Resource)));
    assert_eq!(back.get(&p("m_Tags[0]")).unwrap().as_str(), Some("y"));
}

#[test]
fn insert_and_remove_items() {
    let mut d = particle(Version::V5);
    let op = d.remove(&p("m_Operators"), 0).unwrap();
    assert_eq!(op.ty, WireType::Object);
    d.insert(&p("m_Operators"), 1, op).unwrap();
    assert_eq!(d.get(&p("m_Operators[1].m_flRadius")).unwrap().as_f64(), Some(1.0));
    d.insert(&p("m_Children"), 0, n(WireType::String, Val::String("c".into()))).unwrap();
    assert_eq!(d.get(&p("m_Children[0]")).unwrap().as_str(), Some("c"));
    // A wider number joins a narrower typed array by widening it.
    d.insert(&p("m_Color"), 3, n(WireType::Int64, Val::Int(1 << 33))).unwrap();
    assert!(matches!(d.get(&p("m_Color")).unwrap().value, Val::Typed(Typed { elem: WireType::Int64, .. })));
    let err = d.insert(&p("m_Color"), 0, n(WireType::String, Val::String("s".into()))).unwrap_err();
    assert!(matches!(err, EditError::ElementType { elem: WireType::Int64, got: WireType::String, .. }));
    let back = decode(&d.encode().unwrap()).unwrap();
    assert_eq!(back.to_value(), d.to_value());
}

#[test]
fn a_typed_array_past_255_items_becomes_type_10() {
    let mut d = particle(Version::V5);
    for i in 0..252 {
        d.insert(&p("m_Color"), 3, n(WireType::Int32, Val::Int(i))).unwrap();
    }
    assert_eq!(d.get(&p("m_Color")).unwrap().ty, WireType::ArrayTypedByteLength);
    d.insert(&p("m_Color"), 0, n(WireType::Int32, Val::Int(1))).unwrap();
    assert_eq!(d.get(&p("m_Color")).unwrap().ty, WireType::ArrayTyped);
    assert_eq!(decode(&d.encode().unwrap()).unwrap().root, d.root);
}

#[test]
fn normalize_turns_emptied_typed_arrays_into_plain_ones() {
    let mut d = particle(Version::V4);
    for _ in 0..3 {
        d.remove(&p("m_Color"), 0).unwrap();
    }
    assert!(matches!(d.encode(), Err(s2_kv3::Error::EmptyTypedArray)));
    d.normalize();
    assert_eq!(d.get(&p("m_Color")).unwrap().ty, WireType::Array);
    assert_eq!(decode(&d.encode().unwrap()).unwrap().get(&p("m_Color")).unwrap().to_value(), Value::Array(Vec::new()));
}

// `{ a = [true; n] }` as a typed array in its own lanes.
fn typed_trues(version: Version, ty: WireType, count: usize) -> Vec<u8> {
    let header = Header { version, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
    let root = n(WireType::Object, Val::Object(vec![("a".into(), typed(ty, WireType::True, vec![Val::None; count]))]));
    Document::new(header, root).encode().unwrap()
}

#[test]
fn an_empty_typed_array_is_read_only_when_asked_and_normalize_repairs_it() {
    for (version, ty) in [(Version::V5, WireType::ArrayTypedAux), (Version::V4, WireType::ArrayTypedByteLength)] {
        // The only byte that differs between one and two items is the count: zero it.
        let (one, two) = (typed_trues(version, ty, 1), typed_trues(version, ty, 2));
        let at: Vec<usize> = (0..one.len()).filter(|&i| one[i] != two[i]).collect();
        assert_eq!(at.len(), 1, "{version:?}");
        let mut empty = one.clone();
        empty[at[0]] = 0;
        assert!(matches!(decode(&empty), Err(s2_kv3::Error::EmptyTypedArray)));
        let mut d = s2_kv3::decode_with(&empty, s2_kv3::DecodeOptions { keep_empty_typed: true, ..Default::default() }).unwrap();
        assert_eq!(d.get(&p("a")).unwrap().len(), 0);
        assert!(matches!(d.encode(), Err(s2_kv3::Error::EmptyTypedArray)));
        d.normalize();
        assert_eq!(decode(&d.encode().unwrap()).unwrap().get(&p("a")).unwrap().to_value(), Value::Array(Vec::new()));
    }
}

#[test]
fn get_never_panics_on_odd_paths() {
    let d = particle(Version::V5);
    let mut long = Path::root();
    for _ in 0..10_000 {
        long = long.index(0);
    }
    for path in
        [long, Path::root().index(0), Path::root().key("m_Color").key("x"), Path::root().key("m_Mat").index(0), Path::root().key("m_Color").index(usize::MAX)]
    {
        assert!(d.get(&path).is_none(), "{path}");
    }
    assert_eq!(d.get(&Path::root()).unwrap().ty, WireType::Object);
    let mut d = d;
    let mut long = Path::root();
    for _ in 0..10_000 {
        long = long.key("m_Children").index(0);
    }
    assert!(matches!(d.set_number(&long, 1.into()), Err(EditError::NotFound { .. })));
}

#[test]
fn bounds_are_errors_not_panics() {
    let mut d = particle(Version::V5);
    let before = d.clone();
    assert!(matches!(d.insert(&p("m_Color"), 4, n(WireType::Int32, Val::Int(1))), Err(EditError::Index { index: 4, len: 3, .. })));
    assert!(matches!(d.insert(&p("m_Children"), 2, n(WireType::Null, Val::None)), Err(EditError::Index { index: 2, len: 1, .. })));
    assert!(matches!(d.remove(&p("m_Children"), 1), Err(EditError::Index { .. })));
    assert!(matches!(d.remove(&p("m_Children"), usize::MAX), Err(EditError::Index { .. })));
    assert!(matches!(d.set_number(&p("m_Color[3]"), 1.into()), Err(EditError::NotFound { .. })));
    assert_eq!(d, before);
}

#[test]
fn a_refused_insert_leaves_the_array_alone() {
    let mut d = particle(Version::V5);
    let before = d.clone();
    // A fraction cannot join an integer array; a float node is another family.
    assert!(d.insert(&p("m_Color"), 1, n(WireType::Float, Val::Float(0.5))).is_err());
    assert!(d.insert(&p("m_Color"), 1, n(WireType::Int64, Val::Int(1 << 60))).is_ok());
    assert!(d.insert(&p("m_Color"), 1, n(WireType::UInt64, Val::UInt(u64::MAX))).is_err());
    assert_eq!(d.get(&p("m_Color")).unwrap().to_value().as_f64(), None);
    let mut e = before.clone();
    assert!(e.insert(&p("m_Mask"), 0, n(WireType::Null, Val::None)).is_err());
    assert_eq!(e, before);
    let Some(Val::Typed(t)) = d.get(&p("m_Color")).map(|r| r.value) else { panic!() };
    assert_eq!(t.items.len(), 4);
    assert!(t.items.iter().all(|v| matches!(v, Val::Int(_))));
}

#[test]
fn numbers_convert_exactly_or_not_at_all() {
    let mut d = particle(Version::V5);
    d.set_number(&p("m_Operators[0].m_nCount"), 12.0f64.into()).unwrap();
    assert_eq!(d.get(&p("m_Operators[0].m_nCount")).unwrap().as_i64(), Some(12));
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.5, 1e300] {
        assert!(matches!(d.set_number(&p("m_Operators[0].m_nCount"), bad.into()), Err(EditError::Lossy { .. })), "{bad}");
        assert!(matches!(d.set_number(&p("m_Color[1]"), bad.into()), Err(EditError::Lossy { .. })), "{bad}");
    }
    assert!(matches!(d.set_number(&p("m_nMask"), u64::MAX.into()), Ok(())));
    assert_eq!(d.get(&p("m_nMask")).unwrap().ty, WireType::UInt64);
    // u64::MAX has no exact double; a real node refuses it.
    assert!(matches!(d.set_number(&p("m_Operators[0].m_flRadius"), u64::MAX.into()), Err(EditError::Lossy { .. })));
    assert!(matches!(d.set_number(&p("m_Operators[0].m_flRadius"), i64::MAX.into()), Err(EditError::Lossy { .. })));
    d.set_number(&p("m_Operators[0].m_flRadius"), (1i64 << 40).into()).unwrap();
    // A real node takes NaN and infinity as they are.
    d.set_number(&p("m_Operators[0].m_flRadius"), f64::NAN.into()).unwrap();
    d.set_number(&p("m_Operators[1].m_flRadius"), f64::INFINITY.into()).unwrap();
    // A value past f32 range widens a float node.
    d.set_number(&p("m_Operators[1].m_flRadius"), 1e300.into()).unwrap();
    assert_eq!(d.get(&p("m_Operators[1].m_flRadius")).unwrap().ty, WireType::Double);
    assert!(decode(&d.encode().unwrap()).is_ok());
}

#[test]
fn negative_zero_and_constants_stay_encodable() {
    let mut d = particle(Version::V4);
    d.set_number(&p("m_flScale"), (-0.0f64).into()).unwrap();
    let r = d.get(&p("m_flScale")).unwrap();
    assert_eq!((r.ty, r.value), (WireType::DoubleZero, &Val::None));
    d.set_number(&p("m_nSeed"), 7u64.into()).unwrap();
    d.set_number(&p("m_nSeed"), 0.into()).unwrap();
    let back = decode(&d.encode().unwrap()).unwrap();
    assert_eq!(back.get(&p("m_nSeed")).unwrap().to_value(), Value::Int(0));
    // v4 has no unsigned constants.
    let mut u = Document::new(d.header, n(WireType::Object, Val::Object(vec![("u".into(), n(WireType::UInt32, Val::UInt(5)))])));
    u.set_number(&p("u"), 0.into()).unwrap();
    assert_eq!(u.get(&p("u")).unwrap().ty, WireType::UInt32);
    assert_eq!(decode(&u.encode().unwrap()).unwrap().to_value(), u.to_value());
}

#[test]
fn a_nul_in_a_new_string_is_refused_when_encoding() {
    let mut d = particle(Version::V5);
    d.set_str(&p("m_Mat"), "a\0b").unwrap();
    assert!(matches!(d.encode(), Err(s2_kv3::Error::NulInString { .. })));
    d.set_str(&p("m_Mat"), "fine").unwrap();
    assert!(d.encode().is_ok());
}

#[test]
fn new_strings_join_the_table_of_a_decoded_document() {
    for version in [Version::V4, Version::V5] {
        let mut d = decode(&particle(version).encode().unwrap()).unwrap();
        d.set_str(&p("m_Mat"), "brand_new.vmat").unwrap();
        d.set_str(&p("m_Tags[0]"), "").unwrap();
        let back = decode(&d.encode().unwrap()).unwrap();
        assert_eq!(back.get(&p("m_Mat")).unwrap().as_str(), Some("brand_new.vmat"));
        assert_eq!(back.get(&p("m_Mat")).unwrap().flag, Some(Flag::Resource));
        assert_eq!(back.get(&p("m_Tags[0]")).unwrap().as_str(), Some(""));
        assert_eq!(back.to_value(), d.to_value());
    }
}

#[test]
fn normalize_handles_arrays_of_typed_arrays() {
    use WireType as T;
    let inner = |items: Vec<Val>| Val::Typed(Typed { elem: T::Int32, flag: None, items });
    let root = n(
        T::Object,
        Val::Object(vec![(
            "grid".into(),
            typed(T::ArrayTypedByteLength, T::ArrayTypedByteLength, vec![inner(vec![Val::Int(1)]), inner(vec![Val::Int(2), Val::Int(3)])]),
        )]),
    );
    let mut d = Document::new(particle(Version::V4).header, root);
    d.remove(&p("grid[0]"), 0).unwrap();
    assert!(matches!(d.encode(), Err(s2_kv3::Error::EmptyTypedArray)));
    d.normalize();
    let back = decode(&d.encode().unwrap()).unwrap();
    assert_eq!(
        back.to_value(),
        Value::Object(vec![("grid".into(), Value::Array(vec![Value::Array(vec![]), Value::Array(vec![Value::Int(2), Value::Int(3)])]))])
    );
    // Normalizing a healthy document changes nothing.
    let mut e = particle(Version::V5);
    let before = e.clone();
    e.normalize();
    assert_eq!(e, before);
}

#[test]
fn an_emptied_array_takes_a_new_item_type() {
    let mut d = particle(Version::V5);
    for _ in 0..3 {
        d.remove(&p("m_Color"), 0).unwrap();
    }
    d.insert(&p("m_Color"), 0, n(WireType::Float, Val::Float(0.5))).unwrap();
    assert_eq!(decode(&d.encode().unwrap()).unwrap().get(&p("m_Color[0]")).unwrap().as_f64(), Some(0.5));
}

#[test]
fn patch_reports_skipped_edits() {
    let block = particle(Version::V4).encode().unwrap();
    let edits = vec![
        (p("m_Operators[0].m_flRadius"), Number::from(3.5f64)),
        (p("m_flScale"), Number::from(2.0f64)),
        (p("m_bOn"), Number::from(0)),
        (p("m_Missing"), Number::from(1)),
        (p("m_nMask"), Number::from(0.5f64)),
    ];
    let out = set_numbers(&block, &edits).unwrap();
    assert_eq!(out.skipped, vec![(p("m_bOn"), Skip::NotANumber), (p("m_Missing"), Skip::NotFound), (p("m_nMask"), Skip::Lossy)]);
    let d = decode(&out.bytes).unwrap();
    assert_eq!(d.header.version, Version::V4);
    assert_eq!(d.get(&p("m_Operators[0].m_flRadius")).unwrap().as_f64(), Some(3.5));
    assert_eq!(d.get(&p("m_flScale")).unwrap().ty, WireType::Double);
    let none = set_numbers(&block, &edits[2..]).unwrap();
    assert_eq!(none.bytes, block);
}

#[test]
fn patch_keeps_version_compression_and_everything_else() {
    for version in [Version::V4, Version::V5] {
        for compression in [Compression::None, Compression::Lz4 { frame_size: 16384 }, Compression::Zstd] {
            let mut original = particle(version);
            original.header.compression = compression;
            let block = original.encode().unwrap();
            let edits = [
                (p("m_Operators[1].m_flRadius"), Number::from(9.0f64)),
                (p("m_Color[2]"), Number::from(1i64 << 40)),
                (p("m_nSeed"), Number::from(5)),
                (p("m_bOn"), Number::from(1)),
            ];
            let out = set_numbers(&block, &edits).unwrap();
            assert_eq!(out.skipped, vec![(p("m_bOn"), Skip::NotANumber)]);
            let got = decode(&out.bytes).unwrap();
            let mut want = decode(&block).unwrap();
            want.set_number(&edits[0].0, edits[0].1).unwrap();
            want.set_number(&edits[1].0, edits[1].1).unwrap();
            want.set_number(&edits[2].0, edits[2].1).unwrap();
            assert_eq!(got, want, "{version:?} {compression:?}");
            assert_eq!(got.header, original.header);
            // The untouched members are identical to the original's.
            for untouched in ["m_Mat", "m_Tags", "m_Children", "m_nMask", "m_flScale", "m_Operators[0]"] {
                assert_eq!(got.get(&p(untouched)).unwrap().to_value(), original.get(&p(untouched)).unwrap().to_value(), "{untouched}");
            }
        }
    }
}

#[test]
fn a_patch_that_changes_nothing_returns_the_block_as_it_was() {
    for compression in [Compression::None, Compression::Lz4 { frame_size: 16384 }, Compression::Zstd] {
        let mut d = particle(Version::V5);
        d.header.compression = compression;
        let block = d.encode().unwrap();
        let same = [(p("m_Operators[0].m_flRadius"), Number::from(1.0f64)), (p("m_Color[1]"), Number::from(128)), (p("m_nSeed"), Number::from(0))];
        let out = set_numbers(&block, &same).unwrap();
        assert!(out.skipped.is_empty());
        assert_eq!(out.bytes, block, "{compression:?}");
        assert_eq!(set_numbers(&block, &[]).unwrap().bytes, block);
    }
}

#[test]
fn a_block_that_does_not_decode_is_a_decode_error() {
    let block = particle(Version::V5).encode().unwrap();
    assert!(set_numbers(&block[..block.len() / 2], &[(p("m_nSeed"), 1.into())]).is_err());
    assert!(set_numbers(b"nonsense", &[]).is_err());
    assert!(set_numbers(&[], &[]).is_err());
}

#[test]
fn an_integer_a_float_cannot_hold_is_lossy_not_rounded() {
    let mut d = particle(Version::V5);
    let radius = p("m_Operators[0].m_flRadius");
    d.set_number(&radius, (1i64 << 24).into()).unwrap();
    assert_eq!(d.get(&radius).unwrap().value, &Val::Float(16_777_216.0));
    let before = d.clone();
    for bad in [Number::from((1i64 << 24) + 1), Number::from(u64::MAX), Number::UInt((1 << 24) + 1)] {
        assert!(matches!(d.set_number(&radius, bad), Err(EditError::Lossy { .. })), "{bad:?}");
    }
    assert_eq!(d, before);
    // A double keeps today's rule: rounded to f32, widened only past f32 range.
    d.set_number(&radius, 16_777_217.0f64.into()).unwrap();
    assert_eq!(d.get(&radius).unwrap().value, &Val::Float(16_777_216.0));
    d.set_number(&radius, 1e300.into()).unwrap();
    assert_eq!(d.get(&radius).unwrap().ty, WireType::Double);
}

#[test]
fn a_typed_float_item_refuses_an_inexact_integer_too() {
    let root = n(WireType::Object, Val::Object(vec![("f".into(), typed(WireType::ArrayTypedAux, WireType::Float, vec![Val::Float(0.5), Val::Float(1.5)]))]));
    let mut d = Document::new(Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 }, root);
    let before = d.clone();
    assert!(matches!(d.set_number(&p("f[1]"), ((1i64 << 24) + 1).into()), Err(EditError::Lossy { .. })));
    assert_eq!(d, before);
    d.set_number(&p("f[1]"), 7.into()).unwrap();
    assert_eq!(d.get(&p("f[1]")).unwrap().value, &Val::Float(7.0));
}

#[test]
fn a_node_that_does_not_exist_in_the_version_is_refused_at_insert() {
    let mut d = particle(Version::V4);
    let before = d.clone();
    let bad = [
        n(WireType::UInt32One, Val::None),
        n(WireType::Array, Val::Array(vec![n(WireType::UInt32Zero, Val::None)])),
        typed(WireType::ArrayTypedAux, WireType::Int32, vec![Val::Int(1)]),
        n(WireType::Object, Val::Object(vec![("k".into(), typed(WireType::ArrayTypedAux, WireType::Int32, vec![Val::Int(1)]))])),
        typed(WireType::ArrayTypedByteLength, WireType::UInt32One, vec![Val::None]),
    ];
    for node in bad {
        let r = d.insert(&p("m_Children"), 0, node);
        assert!(matches!(r, Err(EditError::NotInVersion { version: 4, .. })), "{r:?}");
        assert_eq!(d, before);
    }
    // The same nodes are fine in v5, and v4 takes what it has.
    let mut v5 = particle(Version::V5);
    v5.insert(&p("m_Children"), 0, n(WireType::UInt32One, Val::None)).unwrap();
    assert!(v5.encode().is_ok());
    d.insert(&p("m_Children"), 0, n(WireType::UInt32, Val::UInt(1))).unwrap();
    assert!(d.encode().is_ok());
}

#[test]
fn the_same_path_twice_applies_only_the_last_edit() {
    for compression in [Compression::None, Compression::Lz4 { frame_size: 16384 }] {
        let mut d = particle(Version::V5);
        d.header.compression = compression;
        let block = d.encode().unwrap();
        let count = p("m_Operators[0].m_nCount");
        let twice = set_numbers(&block, &[(count.clone(), Number::from(70000)), (count.clone(), Number::from(5))]).unwrap();
        let last = set_numbers(&block, &[(count.clone(), Number::from(5))]).unwrap();
        assert_eq!(twice, last);
        assert_eq!(decode(&twice.bytes).unwrap().get(&count).unwrap().ty, WireType::Int16);
        // A bad first edit is superseded and not reported; a bad last edit is.
        let mixed = set_numbers(&block, &[(count.clone(), Number::from(0.5f64)), (count.clone(), Number::from(6))]).unwrap();
        assert!(mixed.skipped.is_empty());
        let bad_last = set_numbers(&block, &[(count.clone(), Number::from(6)), (count.clone(), Number::from(0.5f64))]).unwrap();
        assert_eq!(bad_last.skipped, vec![(count.clone(), Skip::Lossy)]);
        assert_eq!(bad_last.bytes, block);
    }
}
