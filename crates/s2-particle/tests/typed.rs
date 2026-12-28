#![cfg(feature = "schema")]

mod common;

use common::*;
use s2_kv3::{Flag, Node, NodeRef, Val, Version, WireType};
use s2_particle::schema::Type;
use s2_particle::typed::{
    Color, Curve, CurveKey, DefaultSource, Effective, EnumValue, FloatInput, FloatMap, FloatSource, Gradient, GradientStop, TransformInput, Value, ValueError,
    VecInput,
};
use s2_particle::{Format, List, ParticleFile};

fn read(root: Node, version: Version) -> ParticleFile {
    ParticleFile::read(&file(root, version, Format::CURRENT)).unwrap_or_else(|e| panic!("{e}"))
}

fn nref(n: &Node) -> NodeRef<'_> {
    NodeRef { ty: n.ty, flag: n.flag, value: &n.value }
}

fn float_table(members: Vec<(&str, Node)>) -> Node {
    obj(members)
}

#[test]
fn float_inputs_read_every_form() {
    let pf = Type::FloatInput("CPerParticleFloatInput");
    let lit = |v| Value::FloatInput(FloatInput::literal(v));
    assert_eq!(Value::read(pf, nref(&dbl(2.5))).unwrap(), lit(2.5));
    assert_eq!(Value::read(pf, nref(&int(3))).unwrap(), lit(3.0));
    assert_eq!(Value::read(pf, nref(&Node::new(WireType::True, Val::None))).unwrap(), lit(1.0));
    assert_eq!(Value::read(pf, nref(&s("4.5"))).unwrap(), lit(4.5));
    // A table reads absent members from the float input's defaults: random max is 1.
    let random = float_table(vec![("m_nType", s("PF_TYPE_RANDOM_UNIFORM")), ("m_flRandomMin", dbl(0.5))]);
    let Value::FloatInput(f) = Value::read(pf, nref(&random)).unwrap() else { panic!() };
    let FloatSource::Random { min, max, mode, seed, sign_flip } = f.source else { panic!("{f:?}") };
    assert_eq!((min, max, mode.name, seed, sign_flip), (0.5, 1.0, Some("PF_RANDOM_MODE_CONSTANT"), 0, false));
    let cp = float_table(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nControlPoint", int(3)), ("m_nVectorComponent", int(1))]);
    let Value::FloatInput(f) = Value::read(pf, nref(&cp)).unwrap() else { panic!() };
    assert_eq!(f.source, FloatSource::ControlPoint { control_point: 3, component: 1 });
    let curve = float_table(vec![
        ("m_nType", s("PF_TYPE_PARTICLE_AGE_NORMALIZED")),
        ("m_nMapType", s("PF_MAP_TYPE_CURVE")),
        (
            "m_Curve",
            obj(vec![
                ("m_spline", arr(vec![obj(vec![("x", dbl(0.0)), ("y", dbl(2.0)), ("m_flSlopeIncoming", dbl(0.5)), ("m_flSlopeOutgoing", dbl(0.5))])])),
                ("m_tangents", arr(vec![obj(vec![("m_nIncomingTangent", s("CURVE_TANGENT_SPLINE")), ("m_nOutgoingTangent", s("CURVE_TANGENT_SPLINE"))])])),
                ("m_vDomainMins", vec3([0.0, 0.0, 0.0])),
            ]),
        ),
    ]);
    // A two-number domain is required: three is refused.
    assert!(Value::read(pf, nref(&curve)).is_err());
}

#[test]
fn a_reversed_rope_segment_is_written_back_the_same() {
    let place = obj(vec![("m_nType", s("PF_TYPE_PARTICLE_ROPE_SEGMENT")), ("m_bReverseOrder", Node::new(WireType::True, Val::None))]);
    let set = |value| obj(vec![("_class", s("C_OP_SetFloat")), ("m_InputValue", value)]);
    let stored = file(definition(vec![("m_Operators", arr(vec![set(place)]))]), Version::V5, Format::CURRENT);
    let mut p = ParticleFile::read(&stored).unwrap();
    let value = p.function_mut(List::Operators, 0).unwrap().as_ref().get("m_InputValue").unwrap().unwrap();
    let Value::FloatInput(input) = &value else { panic!("{value:?}") };
    assert_eq!(input.source, FloatSource::RopeSegment { reverse: true });
    p.function_mut(List::Operators, 0).unwrap().set("m_InputValue", &value).unwrap();
    assert_eq!(p.write().unwrap(), stored);
}

#[test]
fn curves_and_gradients_read() {
    let curve = obj(vec![
        ("m_spline", arr(vec![obj(vec![("x", dbl(0.0)), ("y", dbl(2.0)), ("m_flSlopeIncoming", dbl(0.5)), ("m_flSlopeOutgoing", dbl(0.25))])])),
        ("m_tangents", arr(vec![obj(vec![("m_nIncomingTangent", s("CURVE_TANGENT_SPLINE")), ("m_nOutgoingTangent", s("CURVE_TANGENT_LINEAR"))])])),
        ("m_vDomainMins", arr(vec![dbl(0.0), dbl(0.0)])),
        ("m_vDomainMaxs", arr(vec![dbl(1.0), dbl(2.0)])),
    ]);
    let Value::Curve(c) = Value::read(Type::Curve, nref(&curve)).unwrap() else { panic!() };
    assert_eq!(c.keys, [CurveKey { x: 0.0, y: 2.0, slope_in: 0.5, slope_out: 0.25 }]);
    assert_eq!(c.tangents, [("CURVE_TANGENT_SPLINE".to_string(), "CURVE_TANGENT_LINEAR".to_string())]);
    assert_eq!(c.domain_max, [1.0, 2.0]);
    let grad = obj(vec![("m_Stops", arr(vec![obj(vec![("m_flPosition", dbl(0.25)), ("m_Color", arr(vec![int(255), int(0), int(10)]))])]))]);
    let Value::Gradient(g) = Value::read(Type::Gradient, nref(&grad)).unwrap() else { panic!() };
    assert_eq!(g.stops, [GradientStop { position: 0.25, color: Color::rgb(255, 0, 10) }]);
    assert!(Value::read(Type::Gradient, nref(&dbl(1.0))).is_err());
}

#[test]
fn vec_inputs_read_bare_and_table_forms() {
    let pv = Type::VecInput("CPerParticleVecInput");
    assert_eq!(Value::read(pv, nref(&vec3([1.0, 2.0, 3.0]))).unwrap(), Value::VecInput(VecInput::Literal([1.0, 2.0, 3.0])));
    assert_eq!(Value::read(pv, nref(&s("PVEC_COLOR_BLACK"))).unwrap(), Value::VecInput(VecInput::LiteralColor(Color::rgba(0, 0, 0, 255))));
    assert!(Value::read(pv, nref(&s("other"))).is_err());
    // A control point value's scale defaults to one.
    let cp = obj(vec![("m_nType", s("PVEC_TYPE_CP_VALUE")), ("m_nControlPoint", int(2))]);
    assert_eq!(Value::read(pv, nref(&cp)).unwrap(), Value::VecInput(VecInput::ControlPoint { control_point: 2, scale: [1.0; 3] }));
    let comps = obj(vec![("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")), ("m_FloatComponentY", dbl(5.0))]);
    let Value::VecInput(VecInput::Components(c)) = Value::read(pv, nref(&comps)).unwrap() else { panic!() };
    assert_eq!(c[1], FloatInput::literal(5.0));
    assert_eq!(c[0], FloatInput::literal(0.0));
}

#[test]
fn transform_inputs_follow_the_preload() {
    // A bare number is a control point clamped to 0..=63; the rest takes the defaults.
    // A double out of the `int` range is `INT_MIN` after `(int)`, so control point 0.
    for (stored, cp) in [(int(5), 5), (int(-3), 0), (int(99), 63), (dbl(2.9), 2), (s("7"), 7), (dbl(3e9), 0), (dbl(-1e10), 0), (dbl(f64::NAN), 0)] {
        let Value::Transform(t) = Value::read(Type::TransformInput, nref(&stored)).unwrap() else { panic!() };
        assert_eq!((t.kind.name, t.control_point, t.use_orientation), (Some("PT_TYPE_CONTROL_POINT"), cp, true));
    }
    let Value::Transform(t) = Value::read(Type::TransformInput, nref(&obj(vec![("m_nControlPoint", int(1))]))).unwrap() else { panic!() };
    assert_eq!((t.kind.name, t.control_point), (Some("PT_TYPE_CONTROL_POINT"), 1));
}

#[test]
fn enums_and_resources_read_as_the_engine_does() {
    let e = Type::Enum("ParticleEndcapMode_t");
    assert_eq!(Value::read(e, nref(&s("PARTICLE_ENDCAP_ENDCAP_ON"))).unwrap(), Value::Enum(EnumValue { value: 1, name: Some("PARTICLE_ENDCAP_ENDCAP_ON") }));
    assert_eq!(Value::read(e, nref(&s("-1"))).unwrap(), Value::Enum(EnumValue { value: -1, name: Some("PARTICLE_ENDCAP_ALWAYS_ON") }));
    assert_eq!(Value::read(e, nref(&int(7))).unwrap(), Value::Enum(EnumValue { value: 7, name: None }));
    assert!(matches!(Value::read(e, nref(&s("NOPE"))), Err(ValueError::UnknownEnumName { .. })));
    let tex = Type::Resource("InfoForResourceTypeCTextureBase");
    assert_eq!(Value::read(tex, nref(&res("a.vtex"))).unwrap(), Value::Resource("a.vtex".into()));
    assert_eq!(Value::read(tex, nref(&s(""))).unwrap(), Value::Resource(String::new()));
    assert_eq!(Value::read(tex, nref(&s("a.vtex"))), Err(ValueError::Unflagged("a.vtex".into())));
    assert!(Value::read(Type::Color, nref(&arr(vec![int(256), int(0), int(0)]))).is_err());
}

fn renderer_file(version: Version) -> ParticleFile {
    read(
        definition(vec![
            ("m_nBehaviorVersion", int(12)),
            (
                "m_Renderers",
                typed_objects(vec![class(
                    "C_OP_RenderSprites",
                    vec![("m_flAlphaScale", dbl(0.5)), ("m_vecTexturesInput", typed_objects(vec![obj(vec![("m_hTexture", res("materials/a.vtex"))])]))],
                )]),
            ),
            ("m_Operators", typed_objects(vec![class("C_OP_Decay", vec![])])),
        ]),
        version,
    )
}

#[test]
fn setting_a_value_to_itself_changes_nothing() {
    for version in [Version::V4, Version::V5] {
        let mut p = renderer_file(version);
        let before = p.write().unwrap();
        let mut f = p.function_mut(List::Renderers, 0).unwrap();
        f.set("m_flAlphaScale", &Value::FloatInput(FloatInput::literal(0.5))).unwrap();
        // Absent and at its default: still not written.
        f.set("m_flOpStrength", &Value::FloatInput(FloatInput::literal(1.0))).unwrap();
        f.set("m_nOpEndCapState", &Value::Enum(EnumValue::named("ParticleEndcapMode_t", "PARTICLE_ENDCAP_ALWAYS_ON").unwrap())).unwrap();
        let mut decay = p.function_mut(List::Operators, 0).unwrap();
        decay.set("m_bRopeDecay", &Value::Bool(false)).unwrap();
        let mut d = p.definition_mut().unwrap();
        d.set("m_nMaxParticles", &Value::Int(1000)).unwrap();
        assert_eq!(p.write().unwrap(), before);
    }
}

#[test]
fn edits_keep_the_stored_form() {
    let mut p = renderer_file(Version::V5);
    let mut f = p.function_mut(List::Renderers, 0).unwrap();
    f.set("m_flAlphaScale", &Value::FloatInput(FloatInput::literal(0.75))).unwrap();
    let random = FloatInput {
        source: FloatSource::Random {
            min: 1.0,
            max: 2.0,
            mode: EnumValue::named("ParticleFloatRandomMode_t", "PF_RANDOM_MODE_CONSTANT").unwrap(),
            seed: 0,
            sign_flip: false,
        },
        map: FloatMap::Direct,
    };
    f.set("m_flRadiusScale", &Value::FloatInput(random.clone())).unwrap();
    let o = f.as_ref();
    assert_eq!(o.get("m_flAlphaScale").unwrap(), Some(Value::FloatInput(FloatInput::literal(0.75))));
    assert_eq!(o.get("m_flRadiusScale").unwrap(), Some(Value::FloatInput(random)));
    // A bare literal stays bare; a new random is a short table with what differs from the defaults.
    let alpha = o.field("m_flAlphaScale").unwrap().node.unwrap();
    assert_eq!(alpha.as_f64(), Some(0.75));
    let radius = o.field("m_flRadiusScale").unwrap().node.unwrap();
    let keys: Vec<_> = radius.members().map(|(k, _)| k).collect();
    assert_eq!(keys, ["m_nType", "m_flRandomMin", "m_flRandomMax"]);
    let out = p.write().unwrap();
    let again = ParticleFile::read(&out).unwrap();
    let f = again.system().functions(List::Renderers)[0].function().unwrap().typed().unwrap();
    assert_eq!(f.get("m_flAlphaScale").unwrap(), Some(Value::FloatInput(FloatInput::literal(0.75))));
}

#[test]
fn table_members_change_in_place() {
    let table = obj(vec![("m_nType", s("PF_TYPE_LITERAL")), ("m_flLiteralValue", dbl(2.0)), ("m_flLOD0", dbl(9.0))]);
    let mut p = read(definition(vec![("m_Operators", typed_objects(vec![class("C_OP_Decay", vec![("m_flOpStrength", table)])]))]), Version::V5);
    let mut f = p.function_mut(List::Operators, 0).unwrap();
    f.set("m_flOpStrength", &Value::FloatInput(FloatInput::literal(3.0))).unwrap();
    let n = f.as_ref().field("m_flOpStrength").unwrap().node.unwrap();
    let members: Vec<_> = n.members().map(|(k, v)| (k, v.as_f64())).collect();
    assert_eq!(members, [("m_nType", None), ("m_flLiteralValue", Some(3.0)), ("m_flLOD0", Some(9.0))]);
    // The table's members are reachable too.
    let mut table = f.object("m_flOpStrength").unwrap();
    table.set("m_flLOD0", &Value::Float(1.0)).unwrap();
    assert_eq!(table.as_ref().get("m_flLOD0").unwrap(), Some(Value::Float(1.0)));
}

#[test]
fn an_absent_input_is_seeded_with_its_field_default() {
    let mut p = renderer_file(Version::V5);
    let mut f = p.function_mut(List::Operators, 0).unwrap();
    // `m_flOpStrength` is declared by an abstract base: its default comes from the engine's constructor.
    assert_eq!(f.object("m_flOpStrength").unwrap().as_ref().get("m_flLiteralValue").unwrap(), Some(Value::Float(1.0)));
    let mut p = renderer_file(Version::V5);
    let mut f = p.function_mut(List::Renderers, 0).unwrap();
    // Renderer base fields are set per renderer class: not known.
    assert!(matches!(f.object("m_flRadiusScale"), Err(ValueError::UnknownDefault { .. })));
    assert_eq!(f.as_ref().effective("m_flDiffuseAmount").unwrap(), Effective::Unknown);
    let mut p = read(definition(vec![("m_Initializers", typed_objects(vec![class("C_INIT_RingWave", vec![])]))]), Version::V5);
    let mut f = p.function_mut(List::Initializers, 0).unwrap();
    let mut t = f.object("m_flParticlesPerOrbit").unwrap();
    assert_eq!(t.as_ref().get("m_flLiteralValue").unwrap(), Some(Value::Float(-1.0)));
    t.set("m_flLiteralValue", &Value::Float(4.0)).unwrap();
    assert_eq!(f.as_ref().effective("m_flParticlesPerOrbit").unwrap(), Effective::Stored(Value::FloatInput(FloatInput::literal(4.0))));
}

#[test]
fn writes_the_engine_would_refuse_are_errors() {
    let mut p = renderer_file(Version::V5);
    let mut f = p.function_mut(List::Renderers, 0).unwrap();
    assert!(matches!(f.set("m_flNotAField", &Value::Float(1.0)), Err(ValueError::UnknownField { .. })));
    assert!(matches!(f.set("m_flAlphaScale", &Value::Float(1.0)), Err(ValueError::WrongType { .. })));
    assert!(matches!(f.set("m_nOpEndCapState", &Value::Enum(EnumValue { value: 5, name: None })), Err(ValueError::UnknownEnumValue { .. })));
    assert!(matches!(
        f.set("m_nOpEndCapState", &Value::Enum(EnumValue { value: 5, name: Some("PARTICLE_ENDCAP_ENDCAP_ON") })),
        Err(ValueError::UnknownEnumName { .. })
    ));
    assert!(matches!(f.set("m_nOpTimeOffsetSeed", &Value::Int(1 << 40)), Err(ValueError::OutOfRange { .. })));
    assert!(matches!(f.set("m_Notes", &Value::String("a\0b".into())), Err(ValueError::OutOfRange { .. })));
    let mut d = p.definition_mut().unwrap();
    assert!(matches!(d.set("_class", &Value::String("X".into())), Err(ValueError::UnknownField { .. })));
    assert!(matches!(d.set("m_Operators", &Value::Int(1)), Err(ValueError::WrongType { .. })));
    // A resource is always written with its flag.
    d.set("m_hSnapshot", &Value::Resource("particles/x.vsnap".into())).unwrap();
    let n = d.as_ref().field("m_hSnapshot").unwrap().node.unwrap();
    assert_eq!(n.flag, Some(Flag::Resource));
    d.set("m_hSnapshot", &Value::Resource(String::new())).unwrap();
    assert_eq!(d.as_ref().field("m_hSnapshot").unwrap().node.unwrap().flag, None);
}

#[test]
fn fixed_strings_keep_their_bound() {
    let mut p = read(definition(vec![("m_Initializers", typed_objects(vec![class("C_INIT_CreateOnModel", vec![])]))]), Version::V5);
    let mut f = p.function_mut(List::Initializers, 0).unwrap();
    f.set("m_HitboxSetName", &Value::String("x".repeat(127))).unwrap();
    assert!(matches!(f.set("m_HitboxSetName", &Value::String("x".repeat(128))), Err(ValueError::OutOfRange { .. })));
}

#[test]
fn functions_are_added_only_where_the_engine_keeps_them() {
    let mut p = renderer_file(Version::V5);
    assert!(matches!(p.insert_function(List::Operators, 0, "C_OP_NotAClass"), Err(ValueError::UnknownClass(_))));
    assert!(matches!(p.insert_function(List::Operators, 0, "C_OP_RenderSprites"), Err(ValueError::WrongList { .. })));
    assert!(matches!(p.insert_function(List::Operators, 0, "CParticleFunctionOperator"), Err(ValueError::UnknownClass(_))));
    // Behavior version 12 drops the old sequential path initializer on load.
    assert!(matches!(p.insert_function(List::Initializers, 0, "C_INIT_CreateSequentialPath"), Err(ValueError::VersionGate { .. })));
    let mut f = p.insert_function(List::Initializers, 0, "C_INIT_RandomColor").unwrap();
    f.set("m_ColorMin", &Value::Color(Color::rgb(10, 20, 30))).unwrap();
    p.insert_function(List::Operators, 9, "C_OP_FadeOutSimple").unwrap();
    let out = p.write().unwrap();
    let again = ParticleFile::read(&out).unwrap();
    let sys = again.system();
    let classes: Vec<_> = sys.all_functions().iter().map(|f| f.class()).collect();
    assert_eq!(classes, ["C_INIT_RandomColor", "C_OP_Decay", "C_OP_FadeOutSimple", "C_OP_RenderSprites"]);
    let init = sys.functions(List::Initializers)[0].function().unwrap().typed().unwrap();
    assert_eq!(init.get("m_ColorMin").unwrap(), Some(Value::Color(Color::rgb(10, 20, 30))));
    let mut p = again;
    p.remove_function(List::Operators, 0).unwrap();
    p.remove_function(List::Operators, 0).unwrap();
    assert!(matches!(p.remove_function(List::Operators, 0), Err(ValueError::NoFunction { .. })));
    let back = ParticleFile::read(&p.write().unwrap()).unwrap();
    assert!(back.system().functions(List::Operators).is_empty());
}

#[test]
fn colours_compare_as_the_engine_reads_them() {
    assert_eq!(Color::rgb(1, 2, 3), Color::rgba(1, 2, 3, 255));
    assert_ne!(Color::rgb(1, 2, 3), Color::rgba(1, 2, 3, 254));
    // Setting the opaque form of a stored three-component colour changes nothing.
    let init = class("C_INIT_RandomColor", vec![("m_ColorMin", arr(vec![int(10), int(20), int(30)]))]);
    let mut p = read(definition(vec![("m_Initializers", typed_objects(vec![init]))]), Version::V5);
    let before = p.write().unwrap();
    let mut f = p.function_mut(List::Initializers, 0).unwrap();
    f.set("m_ColorMin", &Value::Color(Color::rgba(10, 20, 30, 255))).unwrap();
    // A colour without a dump default reads as `Color()`, opaque black.
    assert_eq!(f.as_ref().effective("m_TintMin").unwrap(), Effective::Default(Value::Color(Color::rgb(0, 0, 0)), DefaultSource::TypeDefault));
    f.set("m_TintMin", &Value::Color(Color::rgba(0, 0, 0, 255))).unwrap();
    assert_eq!(p.write().unwrap(), before);
}

#[test]
fn resource_handles_read_their_constructor_defaults() {
    let p = renderer_file(Version::V5);
    let sprites = p.system().functions(List::Renderers)[0].function().unwrap().typed().unwrap();
    let group = sprites.objects("m_vecTexturesInput").unwrap();
    // The stored texture; an absent one would be the engine's base sprite.
    assert_eq!(group[0].effective("m_hTexture").unwrap(), Effective::Stored(Value::Resource("materials/a.vtex".into())));
    let tex = read(
        definition(vec![("m_Renderers", typed_objects(vec![class("C_OP_RenderSprites", vec![("m_vecTexturesInput", typed_objects(vec![obj(vec![])]))])]))]),
        Version::V5,
    );
    let sprites = tex.system().functions(List::Renderers)[0].function().unwrap().typed().unwrap();
    let base = Effective::Default(Value::Resource("materials/particle/base_sprite.vtex".into()), DefaultSource::Engine);
    assert_eq!(sprites.objects("m_vecTexturesInput").unwrap()[0].effective("m_hTexture").unwrap(), base);
    // Clearing it is a real change: the empty name is written, without the flag.
    let mut tex = tex;
    let mut r = tex.function_mut(List::Renderers, 0).unwrap();
    let mut item = r.item("m_vecTexturesInput", 0).unwrap();
    item.set("m_hTexture", &Value::Resource(String::new())).unwrap();
    let n = item.as_ref().field("m_hTexture").unwrap().node.unwrap();
    assert_eq!((n.as_str(), n.flag), (Some(""), None));
    let d = p.system().typed().unwrap();
    assert_eq!(d.effective("m_hFallback").unwrap(), Effective::Default(Value::Resource(String::new()), DefaultSource::Engine));
}

#[test]
fn stale_keys_can_be_removed_and_fields_cannot() {
    let init = class("C_INIT_CreateWithinSphereTransform", vec![("m_flEndCPGrowthTime", dbl(1.0)), ("m_fRadiusMax", dbl(2.0))]);
    let mut p = read(definition(vec![("m_Initializers", typed_objects(vec![init]))]), Version::V5);
    let mut f = p.function_mut(List::Initializers, 0).unwrap();
    assert_eq!(f.as_ref().unknown_fields(), ["m_flEndCPGrowthTime"]);
    assert!(matches!(f.remove_unknown("m_fRadiusMax"), Err(ValueError::KnownField { .. })));
    assert!(matches!(f.remove_unknown("_class"), Err(ValueError::KnownField { .. })));
    assert_eq!(f.remove_unknown("m_flEndCPGrowthTime"), Ok(true));
    assert_eq!(f.remove_unknown("m_flEndCPGrowthTime"), Ok(false));
    assert!(f.as_ref().unknown_fields().is_empty());
}

#[test]
fn a_list_past_255_items_changes_its_array_kind() {
    let decays = (0..255).map(|_| class("C_OP_Decay", vec![])).collect();
    let mut p = read(definition(vec![("m_nBehaviorVersion", int(12)), ("m_Operators", typed_objects(decays))]), Version::V5);
    let kind = |p: &ParticleFile| p.system().get("m_Operators").unwrap().ty;
    assert_eq!(kind(&p), WireType::ArrayTypedByteLength);
    p.insert_function(List::Operators, 0, "C_OP_Decay").unwrap();
    assert_eq!(kind(&p), WireType::ArrayTyped);
    p.remove_function(List::Operators, 0).unwrap();
    assert_eq!(kind(&p), WireType::ArrayTypedByteLength);
}

#[test]
fn every_function_base_default_is_the_constructors() {
    let lists = definition(vec![
        ("m_Emitters", typed_objects(vec![class("C_OP_InstantaneousEmitter", vec![])])),
        ("m_Initializers", typed_objects(vec![class("C_INIT_RandomLifeTime", vec![])])),
        ("m_PreEmissionOperators", typed_objects(vec![class("C_OP_SetControlPointToCenter", vec![])])),
    ]);
    let p = read(lists, Version::V5);
    let sys = p.system();
    let first = |l| sys.functions(l)[0].function().unwrap().typed().unwrap();
    let e = first(List::Emitters);
    let always = |e: &str| {
        Value::Enum(EnumValue::named(e, if e == "ParticleEndcapMode_t" { "PARTICLE_ENDCAP_ALWAYS_ON" } else { "PARTICLE_TOOLS_STATE_ALWAYS_ON" }).unwrap())
    };
    let want = [
        ("m_flOpStrength", Value::FloatInput(FloatInput::literal(1.0))),
        ("m_nOpEndCapState", always("ParticleEndcapMode_t")),
        ("m_nToolsState", always("ParticleToolsState_t")),
        ("m_flOpStartFadeInTime", Value::Float(0.0)),
        ("m_flOpEndFadeOutTime", Value::Float(0.0)),
        ("m_flOpFadeOscillatePeriod", Value::Float(0.0)),
        ("m_bNormalizeToStopTime", Value::Bool(false)),
        ("m_flOpTimeOffsetMax", Value::Float(0.0)),
        ("m_nOpTimeOffsetSeed", Value::Int(0)),
        ("m_nOpTimeScaleSeed", Value::Int(0)),
        ("m_flOpTimeScaleMin", Value::Float(1.0)),
        ("m_flOpTimeScaleMax", Value::Float(1.0)),
        ("m_bDisableOperator", Value::Bool(false)),
        ("m_Notes", Value::String(String::new())),
        ("m_nEmitterIndex", Value::Int(-1)),
    ];
    for (field, value) in want {
        assert_eq!(e.effective(field).unwrap(), Effective::Default(value, DefaultSource::Engine), "{field}");
    }
    assert_eq!(first(List::Initializers).effective("m_nAssociatedEmitterIndex").unwrap(), Effective::Default(Value::Int(-1), DefaultSource::Engine));
    assert_eq!(first(List::PreEmission).effective("m_bRunOnce").unwrap(), Effective::Default(Value::Bool(false), DefaultSource::Engine));
}

#[test]
fn defaults_name_their_source() {
    let p = renderer_file(Version::V5);
    let sys = p.system();
    let d = sys.typed().unwrap();
    assert_eq!(d.effective("m_nMaxParticles").unwrap(), Effective::Default(Value::Int(1000), DefaultSource::Dump));
    assert_eq!(d.effective("m_nBehaviorVersion").unwrap(), Effective::Stored(Value::Int(12)));
    assert_eq!(d.effective("m_flConstantRotation").unwrap(), Effective::Default(Value::Float(0.0), DefaultSource::TypeDefault));
    let op = sys.functions(List::Operators)[0].function().unwrap().typed().unwrap();
    assert_eq!(op.effective("m_flOpTimeScaleMax").unwrap(), Effective::Default(Value::Float(1.0), DefaultSource::Engine));
    let f = sys.functions(List::Operators)[0].function().unwrap().typed().unwrap();
    assert_eq!(f.class().name, "C_OP_Decay");
    assert!(f.unknown_fields().is_empty());
    let _ = Curve::default();
    let _ = Gradient::default();
    let _ = TransformInput::control_point(1).unwrap();
}

// Two fields of the game's files hold an enum value as a string of digits.
#[test]
fn a_digit_string_reads_as_its_enum_value() {
    for (ty, stored, name) in [("ParticleColorBlendMode_t", "2", "PARTICLEBLEND_DARKEN"), ("BlurFilterType_t", "0", "BLURFILTER_GAUSSIAN")] {
        let ty = Type::Enum(ty);
        let v = Value::read(ty, nref(&s(stored))).unwrap();
        assert_eq!(v, Value::Enum(EnumValue { value: stored.parse().unwrap(), name: Some(name) }));
        assert_eq!(v.to_node(ty, Some(&s(stored)), Version::V5).unwrap(), s(stored));
    }
}

#[test]
fn a_stale_key_survives_an_edit() {
    let init = class("C_INIT_CreateWithinSphereTransform", vec![("m_flEndCPGrowthTime", dbl(1.0))]);
    let mut p = read(definition(vec![("m_nMinCPULevel", int(1)), ("m_Initializers", typed_objects(vec![init]))]), Version::V5);
    p.function_mut(List::Initializers, 0).unwrap().set("m_fRadiusMax", &Value::FloatInput(FloatInput::literal(3.0))).unwrap();
    let again = ParticleFile::read(&p.write().unwrap()).unwrap();
    let sys = again.system();
    assert_eq!(sys.typed().unwrap().unknown_fields(), ["m_nMinCPULevel"]);
    let f = sys.functions(List::Initializers)[0].function().unwrap().typed().unwrap();
    assert_eq!(f.unknown_fields(), ["m_flEndCPGrowthTime"]);
}
