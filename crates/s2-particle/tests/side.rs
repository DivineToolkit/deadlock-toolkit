mod common;

use common::*;
use s2_kv3::{Node, Value, Version};
use s2_particle::{Format, ParticleFile};
use s2_resource::{rerl, FourCC};

fn names(p: &ParticleFile) -> Vec<String> {
    let read = |b| rerl::read(b).unwrap_or_else(|e| panic!("{e}"));
    p.block(FourCC::RERL).map(|b| read(b).into_iter().map(|r| r.name).collect()).unwrap_or_default()
}

fn rewritten(p: &ParticleFile) -> ParticleFile {
    p.write().and_then(|b| ParticleFile::read(&b)).unwrap_or_else(|e| panic!("{e}"))
}

/// A RED2 as the compiler writes one for [`sample`].
fn red2(user: Vec<(&str, Node)>, operators: Vec<(&str, Node)>) -> Vec<u8> {
    let deps = arr(vec![]);
    let root = obj(vec![
        ("m_InputDependencies", deps),
        ("m_SearchableUserData", obj(user)),
        ("m_SubassetReferences", obj(vec![("particle_operator", obj(operators))])),
        ("m_SubassetDefinitions", Node::new(s2_kv3::WireType::Null, s2_kv3::Val::None)),
    ]);
    block(root, Version::V5, Format::Unknown(s2_kv3::Guid::GENERIC))
}

fn sample_red2() -> Vec<u8> {
    red2(
        vec![("particle_groupid", int(0)), ("particle_maxcount", int(32)), ("particle_time_to_sleep", dbl(8.0)), ("IsChildResource", int(0))],
        vec![("C_OP_InstantaneousEmitter", int(1)), ("C_OP_RenderSprites", int(1)), ("C_OP_Decay", int(1))],
    )
}

#[test]
fn rerl_follows_the_flagged_references() {
    // No reference, no RERL; the first one adds it before RED2.
    let bare = definition(vec![("m_Operators", typed_objects(vec![class("C_OP_Decay", vec![])]))]);
    let bytes = file(bare, Version::V5, Format::CURRENT);
    let p = ParticleFile::read(&bytes).unwrap();
    assert_eq!(p.block_kinds().collect::<Vec<_>>(), [FourCC::RED2, FourCC::DATA]);
    assert_eq!(p.write().unwrap(), bytes);
    let with_child = definition(vec![("m_Children", typed_objects(vec![obj(vec![("m_ChildRef", res("particles/B.vpcf"))])]))]);
    let mut doc = p.document().clone();
    doc.root = with_child;
    let q = ParticleFile::read(&file_with_doc(&p, doc)).unwrap();
    assert_eq!(q.block_kinds().collect::<Vec<_>>(), [FourCC::RERL, FourCC::RED2, FourCC::DATA]);
    assert_eq!(names(&q), ["particles/b.vpcf"]);
    // The last one gone drops the block.
    let mut doc = q.document().clone();
    doc.root = definition(vec![("m_Children", typed_objects(vec![obj(vec![("m_ChildRef", s(""))])]))]);
    let r = ParticleFile::read(&file_with_doc(&q, doc)).unwrap();
    assert_eq!(r.block_kinds().collect::<Vec<_>>(), [FourCC::RED2, FourCC::DATA]);
    // Every name once, lowercase, sorted.
    let twice = definition(vec![
        ("m_Children", typed_objects(vec![obj(vec![("m_ChildRef", res("particles/Z.vpcf"))]), obj(vec![("m_ChildRef", res("particles/z.vpcf"))])])),
        ("m_hSnapshot", res("particles/a.vsnap")),
    ]);
    let mut doc = q.document().clone();
    doc.root = twice;
    assert_eq!(names(&ParticleFile::read(&file_with_doc(&q, doc)).unwrap()), ["particles/a.vsnap", "particles/z.vpcf"]);
}

/// The file `p` with its DATA replaced by `doc`, everything else as read; then written by the crate.
fn file_with_doc(p: &ParticleFile, doc: s2_kv3::Document) -> Vec<u8> {
    let mut buf = s2_resource::ResourceBuf::new(1);
    for kind in p.block_kinds() {
        let bytes = if kind == FourCC::DATA { doc.encode().unwrap_or_else(|e| panic!("{e}")) } else { p.block(kind).unwrap_or_default().to_vec() };
        buf.push(kind, bytes).unwrap_or_else(|e| panic!("{e}"));
    }
    ParticleFile::read(&buf.encode()).and_then(|p| p.write()).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn red2_particle_entries_follow_data_from_vpcf63() {
    let bytes = file_with_red2(sample(), Version::V5, Format::CURRENT, sample_red2());
    let p = ParticleFile::read(&bytes).unwrap();
    assert_eq!(p.write().unwrap(), bytes, "consistent entries are left as they are");
    // Stale entries are set again: the count is the definition's, absent means 1000, the operators are recounted.
    let stale = file_with_red2(
        sample(),
        Version::V5,
        Format::CURRENT,
        red2(vec![("particle_maxcount", int(5)), ("IsChildResource", int(0))], vec![("C_OP_Old", int(3))]),
    );
    let q = rewritten(&ParticleFile::read(&stale).unwrap());
    let doc = s2_kv3::decode(q.block(FourCC::RED2).unwrap()).unwrap().to_value();
    let user = doc.get("m_SearchableUserData").unwrap();
    let keys: Vec<_> = user.as_object().unwrap().iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["particle_maxcount", "IsChildResource", "particle_groupid", "particle_time_to_sleep"]);
    assert_eq!(user.get("particle_maxcount"), Some(&Value::Int(32)));
    let ops = doc.get("m_SubassetReferences").unwrap().get("particle_operator").unwrap();
    let ops: Vec<_> = ops.as_object().unwrap().iter().map(|(k, v)| (k.as_str(), v.as_i64().unwrap())).collect();
    assert_eq!(ops, [("C_OP_InstantaneousEmitter", 1), ("C_OP_RenderSprites", 1), ("C_OP_Decay", 1)]);
    // Before vpcf63 the compiler wrote none: RED2 is left alone.
    let old = file_with_red2(sample(), Version::V5, Format::Vpcf(62), red2(vec![("IsChildResource", int(0))], vec![]));
    assert_eq!(ParticleFile::read(&old).unwrap().write().unwrap(), old);
}

#[test]
fn red2_counts_every_enabled_function_from_the_last() {
    let lists = definition(vec![
        ("m_flAggregateRadius", dbl(150.0)),
        ("m_Initializers", typed_objects(vec![class("C_INIT_A", vec![]), class("C_INIT_B", vec![]), class("C_INIT_A", vec![])])),
        (
            "m_Operators",
            typed_objects(vec![
                class("C_OP_X", vec![("m_bDisableOperator", Node::new(s2_kv3::WireType::True, s2_kv3::Val::None))]),
                class("C_OP_SnapshotSkinToBones", vec![]),
            ]),
        ),
    ]);
    let d = s2_particle::particle_data(&lists);
    let user: Vec<_> = d.user.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(user, ["particle_groupid", "particle_maxcount", "particle_aggregation_radius", "particle_time_to_sleep"]);
    let features = &d.subassets[0];
    // Once per root array: the compiler's loop sets the definition's entries for each.
    assert_eq!((features.0.as_str(), &features.1[0]), ("particle_feature", &("Aggregation".to_owned(), 2)));
    let ops = &d.subassets[1].1;
    assert_eq!(ops, &[("C_INIT_A".to_owned(), 2), ("C_INIT_B".to_owned(), 1), ("C_OP_SnapshotSkinToBones".to_owned(), 1)]);
    assert!(features.1.iter().any(|(n, c)| n == "Snapshot" && *c == 1) && features.1.iter().any(|(n, _)| n == "Hitbox"));
}

#[test]
fn red2_defaults_and_operator_order() {
    // An absent count is 1000, as the engine reads it; a stored one is kept.
    let d = s2_particle::particle_data(&definition(vec![("m_Operators", typed_objects(vec![]))]));
    assert_eq!(d.user.iter().find(|(k, _)| k == "particle_maxcount").map(|(_, v)| v), Some(&Value::Int(1000)));
    let d = s2_particle::particle_data(&definition(vec![("m_nMaxParticles", int(7)), ("m_Operators", typed_objects(vec![]))]));
    assert_eq!(d.user.iter().find(|(k, _)| k == "particle_maxcount").map(|(_, v)| v), Some(&Value::Int(7)));
    // Names enter from the last element of a list to the first.
    let d = s2_particle::particle_data(&definition(vec![(
        "m_Operators",
        typed_objects(vec![class("C_OP_A", vec![]), class("C_OP_B", vec![]), class("C_OP_C", vec![])]),
    )]));
    let names: Vec<_> = d.subassets[0].1.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["C_OP_C", "C_OP_B", "C_OP_A"]);
}
