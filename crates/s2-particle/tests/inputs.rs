#![cfg(feature = "schema")]

mod common;

use common::*;
use s2_kv3::{Node, NodeRef, Version, WireType};
use s2_particle::schema::Type;
use s2_particle::typed::{Bias, Color, Curve, CurveKey, EnumValue, FloatInput, FloatMap, FloatSource, Noise, TransformInput, Value, VecInput};

const FLOAT: Type = Type::FloatInput("CParticleFloatInput");

fn nref(n: &Node) -> NodeRef<'_> {
    NodeRef { ty: n.ty, flag: n.flag, value: &n.value }
}

/// Reads a stored input, and checks it is written back unchanged and that a new node of it reads the same.
fn read(ty: Type, stored: &Node) -> Value {
    let v = Value::read(ty, nref(stored)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(&v.to_node(ty, Some(stored), Version::V5).unwrap_or_else(|e| panic!("{e}")), stored);
    let fresh = v.to_node(ty, None, Version::V5).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(Value::read(ty, nref(&fresh)).as_ref(), Ok(&v), "a new node reads differently");
    v
}

fn float(members: Vec<(&str, Node)>) -> FloatInput {
    match read(FLOAT, &obj(members)) {
        Value::FloatInput(f) => f,
        v => panic!("{v:?}"),
    }
}

fn en(name: &str, value: &str) -> EnumValue {
    EnumValue::named(name, value).unwrap_or_else(|e| panic!("{e}"))
}

fn yes() -> Node {
    Node::new(WireType::True, s2_kv3::Val::None)
}

#[test]
fn every_float_source_the_game_uses_is_typed() {
    use FloatSource as S;
    let source = |ty: &str, mut members: Vec<(&str, Node)>| {
        members.insert(0, ("m_nType", s(ty)));
        float(members).source
    };
    assert_eq!(source("PF_TYPE_INVALID", vec![]), S::Invalid);
    let component = vec![("m_nControlPoint", int(3)), ("m_nVectorComponent", int(1))];
    assert_eq!(source("PF_TYPE_CONTROL_POINT_COMPONENT", component), S::ControlPoint { control_point: 3, component: 1 });
    assert_eq!(source("PF_TYPE_COLLECTION_AGE", vec![]), S::CollectionAge);
    assert_eq!(source("PF_TYPE_ENDCAP_AGE", vec![]), S::EndcapAge);
    assert_eq!(source("PF_TYPE_PARTICLE_AGE", vec![]), S::ParticleAge);
    assert_eq!(source("PF_TYPE_PARTICLE_AGE_NORMALIZED", vec![]), S::ParticleAgeNormalized);
    assert_eq!(source("PF_TYPE_PARTICLE_SPEED", vec![]), S::ParticleSpeed);
    assert_eq!(source("PF_TYPE_PARTICLE_NUMBER_NORMALIZED", vec![]), S::ParticleNumberNormalized);
    assert_eq!(source("PF_TYPE_PARTICLE_ROPE_SEGMENT_NORMALIZED", vec![]), S::RopeSegmentNormalized);
    assert_eq!(source("PF_TYPE_PARTICLE_NUMBER", vec![("m_bReverseOrder", yes())]), S::ParticleNumber { reverse: true });
    assert_eq!(source("PF_TYPE_PARTICLE_ROPE_SEGMENT", vec![]), S::RopeSegment { reverse: false });
    assert_eq!(source("PF_TYPE_PARTICLE_ROPE_SEGMENT", vec![("m_bReverseOrder", yes())]), S::RopeSegment { reverse: true });
    let cp = || vec![("m_nControlPoint", int(3))];
    assert_eq!(source("PF_TYPE_CONTROL_POINT_CHANGE_AGE", cp()), S::ControlPointChangeAge { control_point: 3 });
    assert_eq!(source("PF_TYPE_CONTROL_POINT_SPEED", cp()), S::ControlPointSpeed { control_point: 3 });
    assert_eq!(source("PF_TYPE_CONTROL_POINT_DISTANCE", cp()), S::ControlPointDistance { control_point: 3 });
    assert_eq!(source("PF_TYPE_PARTICLE_FLOAT", vec![("m_nScalarAttribute", int(8))]), S::ParticleFloat { attribute: 8 });
    assert_eq!(source("PF_TYPE_PARTICLE_INITIAL_FLOAT", vec![("m_nScalarAttribute", int(7))]), S::ParticleInitialFloat { attribute: 7 });
    let vector = vec![("m_nVectorAttribute", int(21)), ("m_nVectorComponent", int(2))];
    assert_eq!(source("PF_TYPE_PARTICLE_VECTOR_COMPONENT", vector), S::ParticleVectorComponent { attribute: 21, component: 2 });
    let biased = vec![
        ("m_flRandomMin", dbl(2.0)),
        ("m_flRandomMax", dbl(4.0)),
        ("m_nRandomSeed", int(5)),
        ("m_bHasRandomSignFlip", yes()),
        ("m_flBiasParameter", dbl(0.5)),
    ];
    assert_eq!(
        source("PF_TYPE_RANDOM_BIASED", biased),
        S::RandomBiased {
            min: 2.0,
            max: 4.0,
            mode: en("ParticleFloatRandomMode_t", "PF_RANDOM_MODE_CONSTANT"),
            seed: 5,
            sign_flip: true,
            bias: Bias::new(en("ParticleFloatBiasType_t", "PF_BIAS_TYPE_STANDARD"), 0.5),
        }
    );
    // Modes no game file uses keep their name only.
    assert_eq!(source("PF_TYPE_SNAPSHOT_COUNT", vec![]), S::Other(en("ParticleFloatType_t", "PF_TYPE_SNAPSHOT_COUNT")));
}

#[test]
fn noise_reads_its_parameters() {
    let members = vec![
        ("m_nType", s("PF_TYPE_PARTICLE_NOISE")),
        ("m_nNoiseInputVectorAttribute", int(2)),
        ("m_nControlPoint", int(1)),
        ("m_flNoiseOutputMin", dbl(-1.0)),
        ("m_flNoiseOutputMax", dbl(3.0)),
        ("m_flNoiseScale", dbl(0.25)),
        ("m_vecNoiseOffsetRate", vec3([1.0, 2.0, 3.0])),
        ("m_flNoiseOffset", dbl(4.0)),
        ("m_nNoiseOctaves", int(3)),
        ("m_nNoiseTurbulence", s("PF_NOISE_TURB_LOOPY")),
        ("m_flNoiseTurbulenceScale", dbl(2.0)),
        ("m_flNoiseTurbulenceMix", dbl(0.75)),
        ("m_nNoiseType", s("PF_NOISE_TYPE_WORLEY")),
        ("m_nNoiseModifier", s("PF_NOISE_MODIFIER_RINGS")),
    ];
    let mut want = Noise::new().unwrap();
    assert_eq!(float(vec![("m_nType", s("PF_TYPE_PARTICLE_NOISE"))]).source, FloatSource::Noise(Box::new(want.clone())));
    want.position_attribute = 2;
    want.control_point = 1;
    want.output = [-1.0, 3.0];
    want.scale = 0.25;
    want.offset_rate = [1.0, 2.0, 3.0];
    want.offset = 4.0;
    want.octaves = 3;
    want.turbulence = en("PFNoiseTurbulence_t", "PF_NOISE_TURB_LOOPY");
    want.turbulence_scale = 2.0;
    want.turbulence_mix = 0.75;
    want.noise_type = en("PFNoiseType_t", "PF_NOISE_TYPE_WORLEY");
    want.modifier = en("PFNoiseModifier_t", "PF_NOISE_MODIFIER_RINGS");
    assert_eq!(float(members).source, FloatSource::Noise(Box::new(want)));
}

#[test]
fn every_float_map_the_game_uses_is_typed() {
    use FloatMap as M;
    let map = |ty: &str, mut members: Vec<(&str, Node)>| {
        members.splice(0..0, [("m_nType", s("PF_TYPE_PARTICLE_AGE")), ("m_nMapType", s(ty))]);
        float(members).map
    };
    let looped = en("ParticleFloatInputMode_t", "PF_INPUT_MODE_LOOPED");
    let remap = || {
        vec![
            ("m_nInputMode", s("PF_INPUT_MODE_LOOPED")),
            ("m_flInput0", dbl(1.0)),
            ("m_flInput1", dbl(2.0)),
            ("m_flOutput0", dbl(3.0)),
            ("m_flOutput1", dbl(4.0)),
        ]
    };
    assert_eq!(map("PF_MAP_TYPE_DIRECT", vec![]), M::Direct);
    assert_eq!(map("PF_MAP_TYPE_MULT", vec![("m_flMultFactor", dbl(2.5))]), M::Mult { factor: 2.5 });
    assert_eq!(map("PF_MAP_TYPE_REMAP", remap()), M::Remap { input: [1.0, 2.0], output: [3.0, 4.0], mode: looped });
    let bias = Bias::new(en("ParticleFloatBiasType_t", "PF_BIAS_TYPE_STANDARD"), -0.5);
    let mut biased = remap();
    biased.push(("m_flBiasParameter", dbl(-0.5)));
    assert_eq!(map("PF_MAP_TYPE_REMAP_BIASED", biased), M::RemapBiased { input: [1.0, 2.0], output: [3.0, 4.0], mode: looped, bias });
    let notched = vec![
        ("m_flNotchedRangeMin", dbl(1.0)),
        ("m_flNotchedRangeMax", dbl(2.0)),
        ("m_flNotchedOutputOutside", dbl(3.0)),
        ("m_flNotchedOutputInside", dbl(4.0)),
    ];
    assert_eq!(map("PF_MAP_TYPE_NOTCHED", notched), M::Notched { range: [1.0, 2.0], outside: 3.0, inside: 4.0 });
    let round = en("ParticleFloatRoundType_t", "PF_ROUND_TYPE_CEIL");
    assert_eq!(map("PF_MAP_TYPE_ROUND", vec![("m_nRoundType", s("PF_ROUND_TYPE_CEIL"))]), M::Round { kind: round });
    assert_eq!(map("PF_MAP_TYPE_MOD", vec![("m_flCompareValue", dbl(7.0))]), M::Mod { divisor: 7.0 });
    let key = obj(vec![("x", dbl(1.0)), ("y", dbl(2.0)), ("m_flSlopeIncoming", dbl(0.5)), ("m_flSlopeOutgoing", dbl(0.25))]);
    let tangents = obj(vec![("m_nIncomingTangent", s("CURVE_TANGENT_FREE")), ("m_nOutgoingTangent", s("CURVE_TANGENT_MIRROR"))]);
    let curve = obj(vec![
        ("m_spline", arr(vec![key])),
        ("m_tangents", arr(vec![tangents])),
        ("m_vDomainMins", arr(vec![dbl(0.0), dbl(-1.0)])),
        ("m_vDomainMaxs", arr(vec![dbl(8.0), dbl(9.0)])),
    ]);
    let want = Curve {
        keys: vec![CurveKey { x: 1.0, y: 2.0, slope_in: 0.5, slope_out: 0.25 }],
        tangents: vec![("CURVE_TANGENT_FREE".into(), "CURVE_TANGENT_MIRROR".into())],
        domain_min: [0.0, -1.0],
        domain_max: [8.0, 9.0],
    };
    assert_eq!(map("PF_MAP_TYPE_CURVE", vec![("m_nInputMode", s("PF_INPUT_MODE_LOOPED")), ("m_Curve", curve)]), M::Curve { curve: want, mode: looped });
    assert_eq!(map("PF_MAP_TYPE_MIN", vec![]), M::Other(en("ParticleFloatMapType_t", "PF_MAP_TYPE_MIN")));
}

// The engine ignores the map of a literal, but the compiler stores one.
#[test]
fn a_literal_keeps_the_map_stored_with_it() {
    let f = float(vec![("m_nType", s("PF_TYPE_LITERAL")), ("m_flLiteralValue", dbl(2.0)), ("m_nMapType", s("PF_MAP_TYPE_MULT"))]);
    assert_eq!(f, FloatInput { source: FloatSource::Literal(2.0), map: FloatMap::Mult { factor: 1.0 } });
}

const VEC: Type = Type::VecInput("CParticleVecInput");

fn vector(ty: &str, mut members: Vec<(&str, Node)>) -> VecInput {
    members.insert(0, ("m_nType", s(ty)));
    match read(VEC, &obj(members)) {
        Value::VecInput(v) => v,
        v => panic!("{v:?}"),
    }
}

#[test]
fn every_vector_type_the_game_uses_is_typed() {
    use VecInput as V;
    let scale = [2.0, 3.0, 4.0];
    let attribute = || vec![("m_nVectorAttribute", int(2)), ("m_vVectorAttributeScale", vec3(scale))];
    assert_eq!(vector("PVEC_TYPE_INVALID", vec![]), V::Invalid);
    assert_eq!(vector("PVEC_TYPE_PARTICLE_VECTOR", attribute()), V::ParticleVector { attribute: 2, scale });
    assert_eq!(vector("PVEC_TYPE_PARTICLE_INITIAL_VECTOR", attribute()), V::ParticleInitialVector { attribute: 2, scale });
    assert_eq!(vector("PVEC_TYPE_PARTICLE_VELOCITY", vec![("m_vVectorAttributeScale", vec3(scale))]), V::ParticleVelocity { scale });
    let position = vec![("m_nControlPoint", int(5)), ("m_vCPRelativePosition", vec3(scale))];
    assert_eq!(vector("PVEC_TYPE_CP_RELATIVE_POSITION", position), V::ControlPointRelativePosition { control_point: 5, position: scale });
    let direction = vec![("m_nControlPoint", int(5)), ("m_vCPRelativeDir", vec3(scale))];
    assert_eq!(vector("PVEC_TYPE_CP_RELATIVE_DIR", direction), V::ControlPointRelativeDir { control_point: 5, direction: scale });
    let delta = vec![("m_nControlPoint", int(5)), ("m_nDeltaControlPoint", int(6))];
    assert_eq!(vector("PVEC_TYPE_CP_DELTA", delta), V::ControlPointDelta { control_point: 5, delta_control_point: 6 });
    let mut offset = attribute();
    offset.extend([("m_vRandomMin", vec3([1.0; 3])), ("m_vRandomMax", vec3([5.0; 3]))]);
    assert_eq!(vector("PVEC_TYPE_RANDOM_UNIFORM_OFFSET", offset), V::RandomOffset { min: [1.0; 3], max: [5.0; 3], attribute: 2, scale });
    let interp = || {
        vec![
            ("m_FloatInterp", obj(vec![("m_nType", s("PF_TYPE_PARTICLE_AGE"))])),
            ("m_flInterpInput0", dbl(1.0)),
            ("m_flInterpInput1", dbl(2.0)),
            ("m_vInterpOutput0", vec3([3.0; 3])),
            ("m_vInterpOutput1", vec3(scale)),
        ]
    };
    let age = || Box::new(FloatInput { source: FloatSource::ParticleAge, map: FloatMap::Direct });
    let output = [[3.0; 3], scale];
    assert_eq!(vector("PVEC_TYPE_FLOAT_INTERP_CLAMPED", interp()), V::InterpClamped { input: age(), range: [1.0, 2.0], output });
    assert_eq!(vector("PVEC_TYPE_FLOAT_INTERP_OPEN", interp()), V::InterpOpen { input: age(), range: [1.0, 2.0], output });
    let gravity = en("ParticleVecType_t", "PVEC_TYPE_PARTICLE_GRAVITY");
    assert_eq!(vector("PVEC_TYPE_PARTICLE_GRAVITY", vec![]), V::Other(gravity));
    // A literal colour inside a table stays as it was.
    let colour = vec![("m_LiteralColor", arr(vec![int(1), int(2), int(3)]))];
    assert_eq!(vector("PVEC_TYPE_LITERAL_COLOR", colour), V::LiteralColor(Color::rgb(1, 2, 3)));
}

#[test]
fn transform_inputs_keep_the_fields_of_each_type() {
    let transform = |ty: &str, mut members: Vec<(&str, Node)>| {
        members.insert(0, ("m_nType", s(ty)));
        match read(Type::TransformInput, &obj(members)) {
            Value::Transform(t) => t,
            v => panic!("{v:?}"),
        }
    };
    let range = vec![("m_nControlPoint", int(2)), ("m_nControlPointRangeMax", int(9)), ("m_flEndCPGrowthTime", dbl(1.5))];
    let got = transform("PT_TYPE_CONTROL_POINT_RANGE", range);
    assert_eq!((got.control_point, got.range_max, got.growth_time), (2, 9, 1.5));
    let got = transform("PT_TYPE_NAMED_VALUE", vec![("m_NamedValue", s("muzzle"))]);
    assert_eq!((got.kind, got.name.as_str()), (en("ParticleTransformType_t", "PT_TYPE_NAMED_VALUE"), "muzzle"));
    let plain = TransformInput::control_point(4).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((plain.control_point, plain.range_max, plain.growth_time, plain.name.as_str()), (4, 0, 0.0, ""));
}

#[test]
fn a_transform_input_keeps_what_its_type_does_not_use() {
    let odd = || vec![("m_nControlPoint", int(1)), ("m_NamedValue", int(5)), ("m_flEndCPGrowthTime", s("soon")), ("m_nControlPointRangeMax", s("x"))];
    let stored = obj(odd());
    let Ok(Value::Transform(mut t)) = Value::read(Type::TransformInput, nref(&stored)) else { panic!("does not read") };
    assert_eq!(t, TransformInput::control_point(1).unwrap());
    let write = |t: &TransformInput| Value::Transform(t.clone()).to_node(Type::TransformInput, Some(&stored), Version::V5).unwrap();
    assert_eq!(write(&t), stored);
    // Only the changed fields change.
    t.control_point = 2;
    t.growth_time = 1.5;
    let mut want = odd();
    want[0].1 = int(2);
    want[2].1 = dbl(1.5);
    assert_eq!(write(&t), obj(want));
    // The type that uses a field reads and replaces it.
    for (ty, field, bad) in [
        ("PT_TYPE_NAMED_VALUE", "m_NamedValue", int(5)),
        ("PT_TYPE_CONTROL_POINT_RANGE", "m_flEndCPGrowthTime", s("soon")),
        ("PT_TYPE_CONTROL_POINT_RANGE", "m_nControlPointRangeMax", s("x")),
    ] {
        assert!(Value::read(Type::TransformInput, nref(&obj(vec![("m_nType", s(ty)), (field, bad)]))).is_err(), "{field}");
    }
    t.kind = en("ParticleTransformType_t", "PT_TYPE_NAMED_VALUE");
    let Ok(Value::Transform(named)) = Value::read(Type::TransformInput, nref(&write(&t))) else { panic!("does not read") };
    assert_eq!(named.name, "");
}
