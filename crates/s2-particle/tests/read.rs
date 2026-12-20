mod common;

use common::*;
use s2_kv3::{Node, Val, Version, WireType};
use s2_particle::{Entry, Error, Format, List, ParticleFile};
use s2_resource::FourCC;

#[test]
fn reads_and_writes_back_the_same_bytes() {
    for version in [Version::V4, Version::V5] {
        for format in [Format::Vpcf(61), Format::CURRENT] {
            let bytes = file(sample(), version, format);
            let p = ParticleFile::read(&bytes).unwrap();
            assert_eq!(p.write().unwrap(), bytes);
            assert_eq!((p.format(), p.kv3_version()), (format, version));
            assert_eq!(p.block(FourCC::RED2), Some(&b"red2 bytes"[..]));
            assert_eq!(p.block_kinds().collect::<Vec<_>>(), [FourCC::RERL, FourCC::RED2, FourCC::DATA]);
        }
    }
}

#[test]
fn lists_children_and_references() {
    let p = ParticleFile::read(&file(sample(), Version::V5, Format::CURRENT)).unwrap();
    let sys = p.system();
    assert_eq!(sys.behavior_version(), 12);
    let ops = sys.functions(List::Operators);
    assert!(matches!(ops[0], Entry::Null));
    let decay = ops[1].function().unwrap();
    assert_eq!((decay.class(), decay.index, decay.path().to_string()), ("C_OP_Decay", 1, "m_Operators[1]".to_string()));
    let emit = sys.functions(List::Emitters)[0].function().unwrap();
    assert_eq!(emit.class(), "C_OP_InstantaneousEmitter");
    assert_eq!(emit.fields().map(|(k, _)| k).collect::<Vec<_>>(), ["m_nParticlesToEmit"]);
    assert_eq!(emit.get("m_nParticlesToEmit").and_then(|n| n.as_f64()), Some(5.0));
    assert!(sys.functions(List::Forces).is_empty());
    assert_eq!(sys.all_functions().iter().map(|f| f.class()).collect::<Vec<_>>(), ["C_OP_InstantaneousEmitter", "C_OP_Decay", "C_OP_RenderSprites"]);
    let kids = sys.children();
    assert_eq!((kids.len(), kids[0].name(), kids[0].end_cap(), kids[0].delay()), (1, Some("particles/child.vpcf"), true, 0.0));
    let refs = sys.references();
    let names: Vec<_> = refs.iter().map(|r| (r.path.to_string(), r.name, r.extension())).collect();
    assert_eq!(
        names,
        [
            ("m_Renderers[0].m_vecTexturesInput[0].m_hTexture".to_string(), "materials/a.vtex", Some("vtex")),
            ("m_Children[0].m_ChildRef".to_string(), "particles/child.vpcf", Some("vpcf"))
        ]
    );
}

#[test]
fn behavior_version_is_zero_when_absent() {
    let p = ParticleFile::read(&file(definition(vec![]), Version::V5, Format::CURRENT)).unwrap();
    assert_eq!(p.system().behavior_version(), 0);
}

#[test]
fn refuses_what_the_loader_refuses() {
    let ok = block(sample(), Version::V5, Format::CURRENT);
    assert!(matches!(ParticleFile::read(&file_with(0, Some(ok.clone()))), Err(Error::ResourceVersion(0))));
    assert!(matches!(ParticleFile::read(&file_with(1, None)), Err(Error::Resource(_))));
    assert!(matches!(ParticleFile::read(&file_with(1, Some(vec![1, 2, 3]))), Err(Error::Kv3(_))));
    let wrong_root = class("CParticleSystemDefinitionX", vec![]);
    assert!(matches!(ParticleFile::read(&file(wrong_root, Version::V5, Format::CURRENT)), Err(Error::RootClass(Some(_)))));
    assert!(matches!(ParticleFile::read(&file(obj(vec![]), Version::V5, Format::CURRENT)), Err(Error::RootClass(None))));
    assert!(matches!(ParticleFile::read(&file(int(1), Version::V5, Format::CURRENT)), Err(Error::RootNotObject(_))));
    let no_class = definition(vec![("m_Operators", arr(vec![obj(vec![("m_flX", dbl(1.0))])]))]);
    let e = ParticleFile::read(&file(no_class, Version::V5, Format::CURRENT)).unwrap_err();
    assert_eq!(e.to_string(), "m_Operators[0] has no `_class` string, so the engine refuses the whole file");
    let not_list = definition(vec![("m_Renderers", obj(vec![]))]);
    assert!(matches!(ParticleFile::read(&file(not_list, Version::V5, Format::CURRENT)), Err(Error::NotAList { .. })));
    let bad_item = definition(vec![("m_Renderers", arr(vec![int(3)]))]);
    assert!(matches!(ParticleFile::read(&file(bad_item, Version::V5, Format::CURRENT)), Err(Error::NotAnObject { .. })));
    let bad_child = definition(vec![("m_Children", arr(vec![Node::new(WireType::Null, Val::None)]))]);
    assert!(matches!(ParticleFile::read(&file(bad_child, Version::V5, Format::CURRENT)), Err(Error::NotAnObject { .. })));
}

#[test]
fn a_foreign_guid_is_reported_not_refused() {
    let p = ParticleFile::read(&file(sample(), Version::V5, Format::Unknown(s2_kv3::Guid::GENERIC))).unwrap();
    assert_eq!(p.format(), Format::Unknown(s2_kv3::Guid::GENERIC));
    assert!(!p.format().is_current());
}

#[test]
fn heap_limit_reaches_the_decoder() {
    let bytes = file(sample(), Version::V5, Format::CURRENT);
    assert!(matches!(ParticleFile::read_with(&bytes, s2_particle::Limits::new(16)), Err(Error::Kv3(_))));
}
