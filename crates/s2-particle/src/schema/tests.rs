use super::*;

#[test]
fn tables_are_sorted_for_lookup() {
    let s = schema();
    assert!(s.classes.windows(2).all(|w| w[0].name < w[1].name));
    assert!(s.enums.windows(2).all(|w| w[0].name < w[1].name));
    assert!(s.build >= 6909);
    assert_eq!(s.class("C_OP_Decay").map(|c| c.name), Some("C_OP_Decay"));
    assert!(s.class("C_OP_NotAClass").is_none());
}

#[test]
fn classes_know_their_list_and_chain() {
    let s = schema();
    let sprites = s.class("C_OP_RenderSprites").unwrap();
    assert_eq!(sprites.list, Some(List::Renderers));
    assert!(sprites.is_function());
    let chain: Vec<_> = s.chain("C_OP_RenderSprites").iter().map(|c| c.name).collect();
    assert_eq!(chain, ["C_OP_RenderSprites", "CBaseRendererSource2", "CParticleFunctionRenderer", "CParticleFunction"]);
    assert!(s.derives_from("C_OP_RenderSprites", "CParticleFunction"));
    assert!(!s.class("CParticleFunctionRenderer").unwrap().is_function());
    // Pre-emission operators derive from the operator base, but their list is the nearer base.
    assert_eq!(s.class("C_OP_SetSingleControlPointPosition").unwrap().list, Some(List::PreEmission));
    let (owner, f) = s.field("C_OP_RenderSprites", "m_flOpStrength").unwrap();
    assert_eq!((owner.name, f.ty), ("CParticleFunction", Type::FloatInput("CParticleCollectionFloatInput")));
    assert_eq!(s.fields("C_OP_Decay").first().map(|(c, _)| c.name), Some("CParticleFunction"));
    assert!(s.field("C_OP_Decay", "m_flNotAField").is_none());
}

#[test]
fn version_gates_and_defaults_come_from_the_dump() {
    let s = schema();
    let path = s.class("C_INIT_CreateSequentialPath").unwrap();
    assert_eq!((path.max_version, path.replacement), (Some(7), Some("C_INIT_CreateSequentialPathV2")));
    assert_eq!(s.class("C_OP_InheritFromParentParticlesV2").unwrap().min_version, Some(9));
    assert!(s.class("C_OP_RenderPoints").unwrap().obsolete);
    let (_, emission) = s.field("C_OP_ContinuousEmitter", "m_flEmissionScale").unwrap();
    assert_eq!(emission.max_version, Some(1));
    let (_, max) = s.field(crate::DEFINITION_CLASS, "m_nMaxParticles").unwrap();
    assert_eq!(max.default, Some(DefaultValue::Number(1000.0)));
    let (_, bbox) = s.field(crate::DEFINITION_CLASS, "m_BoundingBoxMin").unwrap();
    assert_eq!(bbox.default, Some(DefaultValue::Numbers(&[-10.0, -10.0, -10.0])));
    let (_, input) = s.field("CParticleFloatInput", "m_nType").unwrap();
    assert_eq!(input.default, Some(DefaultValue::Str("PF_TYPE_LITERAL")));
    assert!(!s.class("CParticleFunction").unwrap().dump_defaults);
    assert!(!s.class("CBaseRendererSource2").unwrap().dump_defaults);
    assert!(s.class("C_OP_Decay").unwrap().dump_defaults);
}

#[test]
fn enums_have_their_values() {
    let s = schema();
    let e = s.enum_named("ParticleEndcapMode_t").unwrap();
    assert_eq!(e.value("PARTICLE_ENDCAP_ALWAYS_ON"), Some(-1));
    assert_eq!(e.name_of(1), Some("PARTICLE_ENDCAP_ENDCAP_ON"));
    assert!(s.enum_named("ParticleAttachment_t").is_some());
}

#[test]
fn every_named_type_is_in_the_table() {
    let s = schema();
    fn check(s: &Schema, t: Type, at: &str) {
        match t {
            Type::Enum(n) => assert!(s.enum_named(n).is_some(), "{at}: {n}"),
            Type::Class(n) | Type::Pointer(n) | Type::FloatInput(n) | Type::VecInput(n) => assert!(s.class(n).is_some(), "{at}: {n}"),
            Type::Vec(inner) => check(s, *inner, at),
            Type::Resource(_) => assert!(t.resource_extension().is_some(), "{at}"),
            _ => {}
        }
    }
    for c in s.classes {
        if let Some(p) = c.parent {
            let known = s.class(p).is_some() || matches!(p, "CBasePulseGraphInstance");
            assert!(known, "{} has an unknown base {p}", c.name);
        }
        for f in c.fields {
            check(s, f.ty, &format!("{}.{}", c.name, f.name));
        }
    }
}
