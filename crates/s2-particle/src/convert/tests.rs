use s2_kv3::{Node, Typed, Val, Value, Version, WireType};

use super::*;

fn s(v: &str) -> Node {
    Node::new(WireType::String, Val::String(v.into()))
}

fn int(v: i64) -> Node {
    Node::new(WireType::Int32, Val::Int(v))
}

fn dbl(v: f64) -> Node {
    Node::new(WireType::Double, Val::Double(v))
}

fn vec3(v: [f64; 3]) -> Node {
    Node::new(WireType::ArrayTypedAux, Val::Typed(Typed { elem: WireType::Double, flag: None, items: v.iter().map(|d| Val::Double(*d)).collect() }))
}

fn obj(members: Vec<(&str, Node)>) -> Node {
    Node::new(WireType::Object, Val::Object(members.into_iter().map(|(k, n)| (k.to_owned(), n)).collect()))
}

fn class(name: &str, mut members: Vec<(&str, Node)>) -> Node {
    members.insert(0, ("_class", s(name)));
    obj(members)
}

/// A definition with one initializer, as a v5 typed list.
fn system(function: Node) -> Node {
    let list = Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Object, flag: None, items: vec![function.value] }));
    class("CParticleSystemDefinition", vec![("m_Initializers", list)])
}

fn run(from: u8, function: Node) -> Value {
    let mut root = system(function);
    let n = step(from, &mut root, Version::V5).unwrap();
    assert_eq!(n, 1, "the step acts on its one class");
    let Value::Object(m) = root.to_value() else { panic!() };
    m.into_iter().find(|(k, _)| k == "m_Initializers").and_then(|(_, v)| v.as_array().and_then(|a| a.first().cloned())).unwrap()
}

fn keys(v: &Value) -> Vec<&str> {
    v.as_object().unwrap().iter().map(|(k, _)| k.as_str()).collect()
}

fn f(v: f32) -> Value {
    Value::Double(f64::from(v))
}

fn floats(v: &[f32]) -> Value {
    Value::Array(v.iter().map(|x| f(*x)).collect())
}

const SPHERE: &str = "C_INIT_CreateWithinSphereTransform";

#[test]
fn a_literal_local_speed_is_rebuilt_with_y_negated_and_moved_last() {
    let min = obj(vec![("m_nType", s("PVEC_TYPE_LITERAL")), ("m_vLiteralValue", vec3([0.1, 50.0, 3.0])), ("m_LiteralColor", int(7))]);
    let out = run(61, class(SPHERE, vec![("m_LocalCoordinateSystemSpeedMin", min), ("m_fRadiusMax", dbl(4.0))]));
    assert_eq!(keys(&out), ["_class", "m_fRadiusMax", "m_LocalCoordinateSystemSpeedMin"]);
    let min = out.get("m_LocalCoordinateSystemSpeedMin").unwrap();
    assert_eq!(keys(min), ["m_nType", "m_vLiteralValue"]);
    // Values pass through f32.
    assert_eq!(min.get("m_vLiteralValue"), Some(&floats(&[0.1, -50.0, 3.0])));
    // An absent type is a literal; a bare vector is left alone.
    let no_type = obj(vec![("m_vLiteralValue", vec3([1.0, 2.0, 3.0]))]);
    let out = run(61, class(SPHERE, vec![("m_LocalCoordinateSystemSpeedMin", no_type), ("m_LocalCoordinateSystemSpeedMax", vec3([1.0, 2.0, 3.0]))]));
    assert_eq!(out.get("m_LocalCoordinateSystemSpeedMin").unwrap().get("m_vLiteralValue"), Some(&floats(&[1.0, -2.0, 3.0])));
    assert_eq!(out.get("m_LocalCoordinateSystemSpeedMax"), Some(&vec3([1.0, 2.0, 3.0]).to_value()));
}

#[test]
fn other_vector_kinds_negate_in_place() {
    let random =
        obj(vec![("m_nType", s("PVEC_TYPE_RANDOM_UNIFORM")), ("m_vRandomMin", vec3([1.0, 2.0, 3.0])), ("m_vRandomMax", vec3([4.0, 5.0, 6.0])), ("x", int(1))]);
    let cp = obj(vec![("m_nType", s("PVEC_TYPE_CP_VALUE"))]);
    let out = run(61, class(SPHERE, vec![("m_LocalCoordinateSystemSpeedMin", random), ("m_LocalCoordinateSystemSpeedMax", cp)]));
    assert_eq!(keys(&out), ["_class", "m_LocalCoordinateSystemSpeedMin", "m_LocalCoordinateSystemSpeedMax"]);
    let min = out.get("m_LocalCoordinateSystemSpeedMin").unwrap();
    assert_eq!(keys(min), ["m_nType", "m_vRandomMin", "m_vRandomMax", "x"]);
    assert_eq!(min.get("m_vRandomMax"), Some(&floats(&[4.0, -5.0, 6.0])));
    // An absent member reads as zeros and is written back with -0.
    let scale = out.get("m_LocalCoordinateSystemSpeedMax").unwrap().get("m_vCPValueScale").unwrap();
    let Value::Array(v) = scale else { panic!() };
    assert!(matches!(v[1], Value::Double(d) if d == 0.0 && d.is_sign_negative()));
    // A vector of the wrong length reads as zeros.
    let interp = obj(vec![("m_nType", s("PVEC_TYPE_FLOAT_INTERP_CLAMPED")), ("m_vInterpOutput0", vec3([1.0, 2.0, 3.0])), ("m_vInterpOutput1", obj(vec![]))]);
    let out = run(61, class(SPHERE, vec![("m_LocalCoordinateSystemSpeedMax", interp)]));
    let max = out.get("m_LocalCoordinateSystemSpeedMax").unwrap();
    assert_eq!(max.get("m_vInterpOutput0"), Some(&floats(&[1.0, -2.0, 3.0])));
    assert_eq!(max.get("m_vInterpOutput1"), Some(&floats(&[0.0, -0.0, 0.0])));
}

fn components(y: Node) -> Value {
    let max = obj(vec![("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")), ("m_FloatComponentY", y)]);
    let out = run(61, class(SPHERE, vec![("m_LocalCoordinateSystemSpeedMax", max)]));
    out.get("m_LocalCoordinateSystemSpeedMax").unwrap().get("m_FloatComponentY").unwrap().clone()
}

#[test]
fn a_float_component_y_negates_its_outputs() {
    let lit = components(obj(vec![("m_flLiteralValue", dbl(2.5))]));
    assert_eq!(lit.get("m_flLiteralValue"), Some(&f(-2.5)));
    let random = components(obj(vec![("m_nType", s("PF_TYPE_RANDOM_BIASED")), ("m_flRandomMin", dbl(1.0)), ("m_flRandomMax", dbl(3.0))]));
    assert_eq!((random.get("m_flRandomMin"), random.get("m_flRandomMax")), (Some(&f(-1.0)), Some(&f(-3.0))));
    // A direct control point component becomes a multiply by the negated factor (absent: -0).
    let cp = components(obj(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nMapType", s("PF_MAP_TYPE_DIRECT")), ("m_flMultFactor", dbl(2.0))]));
    assert_eq!((cp.get("m_nMapType"), cp.get("m_flMultFactor")), (Some(&Value::String("PF_MAP_TYPE_MULT".into())), Some(&f(-2.0))));
    // Without a map type it is left alone, as the engine does.
    let bare_cp = obj(vec![("m_nType", s("PF_TYPE_CONTROL_POINT_COMPONENT"))]);
    assert_eq!(components(bare_cp.clone()), bare_cp.to_value());
    let lod = components(obj(vec![("m_nType", s("PF_TYPE_PARTICLE_DETAIL_LEVEL")), ("m_flLOD2", dbl(4.0))]));
    assert_eq!(keys(&lod), ["m_nType", "m_flLOD2", "m_flLOD0", "m_flLOD1", "m_flLOD3"]);
    assert_eq!(lod.get("m_flLOD2"), Some(&f(-4.0)));
    let remap = components(obj(vec![("m_nType", s("PF_TYPE_PARTICLE_AGE")), ("m_nMapType", s("PF_MAP_TYPE_REMAP")), ("m_flOutput1", dbl(8.0))]));
    assert_eq!(remap.get("m_flOutput1"), Some(&f(-8.0)));
    let curve = obj(vec![
        ("m_vDomainMins", Node::new(WireType::Array, Val::Array(vec![dbl(0.0), dbl(1.0)]))),
        ("m_vDomainMaxs", Node::new(WireType::Array, Val::Array(vec![dbl(1.0), dbl(5.0)]))),
    ]);
    let c = components(obj(vec![("m_nType", s("PF_TYPE_PARTICLE_AGE")), ("m_nMapType", s("PF_MAP_TYPE_CURVE")), ("m_Curve", curve)]));
    let c = c.get("m_Curve").unwrap();
    assert_eq!((c.get("m_vDomainMins"), c.get("m_vDomainMaxs")), (Some(&floats(&[0.0, -1.0])), Some(&floats(&[1.0, -5.0]))));
    // A bare Y is not converted.
    assert_eq!(components(dbl(2.0)), Value::Double(2.0));
}

#[test]
fn a_curve_map_without_a_curve_is_the_engine_crash() {
    let y = obj(vec![("m_nType", s("PF_TYPE_PARTICLE_AGE")), ("m_nMapType", s("PF_MAP_TYPE_CURVE"))]);
    let max = obj(vec![("m_nType", s("PVEC_TYPE_FLOAT_COMPONENTS")), ("m_FloatComponentY", y)]);
    let mut root = system(class(SPHERE, vec![("m_LocalCoordinateSystemSpeedMax", max)]));
    let e = step(61, &mut root, Version::V5).unwrap_err();
    assert!(matches!(&e, Error::Conversion { from: 61, path, .. } if path.to_string() == "m_Initializers[0]"), "{e}");
}

#[test]
fn class_names_compare_exactly() {
    let mut root =
        system(class("c_init_createwithinspheretransform", vec![("m_LocalCoordinateSystemSpeedMin", obj(vec![("m_vLiteralValue", vec3([1.0, 2.0, 3.0]))]))]));
    let before = root.clone();
    assert_eq!(step(61, &mut root, Version::V5).unwrap(), 0);
    assert_eq!(root, before);
}

#[test]
fn remap_average_moves_its_ranges_into_a_remap_input() {
    let out = run(62, class("C_OP_RemapAverageScalarValuetoCP", vec![("m_flInputMax", dbl(10.0)), ("m_flOutputMin", s("2")), ("m_nField", int(3))]));
    assert_eq!(keys(&out), ["_class", "m_nField", "m_flOutputRemap"]);
    let r = out.get("m_flOutputRemap").unwrap();
    assert_eq!(keys(r), ["m_nType", "m_nMapType", "m_flInput0", "m_flInput1", "m_flOutput0", "m_flOutput1"]);
    assert_eq!(r.get("m_nType"), Some(&Value::String("PF_TYPE_INVALID".into())));
    let got: Vec<_> = ["m_flInput0", "m_flInput1", "m_flOutput0", "m_flOutput1"].iter().map(|k| r.get(k).cloned().unwrap()).collect();
    assert_eq!(got, [f(0.0), f(10.0), f(2.0), f(1.0)]);
}

#[test]
fn place_on_ground_traces_along_an_attribute_only_when_asked() {
    const C: &str = "C_INIT_PositionPlaceOnGround";
    let out = run(
        63,
        class(C, vec![("m_bTraceAlongNormal", s("Yes")), ("m_nTraceDirectionAttribute", int(5)), ("m_bSetNormal", Node::new(WireType::True, Val::None))]),
    );
    assert_eq!(keys(&out), ["_class", "m_bSetNormal", "m_nGroundNormalAttribute", "m_vecTraceDir"]);
    assert_eq!(out.get("m_nGroundNormalAttribute"), Some(&Value::Int(5)));
    let dir = out.get("m_vecTraceDir").unwrap();
    assert_eq!((dir.get("m_nType"), dir.get("m_nVectorAttribute")), (Some(&Value::String("PVEC_TYPE_PARTICLE_VECTOR".into())), Some(&Value::Int(5))));
    // The default attribute is 21; an existing trace direction keeps its other members.
    let out = run(63, class(C, vec![("m_bTraceAlongNormal", int(2)), ("m_vecTraceDir", obj(vec![("m_vLiteralValue", vec3([0.0, 0.0, -1.0]))]))]));
    assert_eq!(keys(out.get("m_vecTraceDir").unwrap()), ["m_vLiteralValue", "m_nType", "m_nVectorAttribute"]);
    assert_eq!(out.get("m_vecTraceDir").unwrap().get("m_nVectorAttribute"), Some(&Value::Int(21)));
    let untouched = class(C, vec![("m_bTraceAlongNormal", Node::new(WireType::False, Val::None))]);
    assert_eq!(run(63, untouched.clone()), untouched.to_value());
}

#[test]
fn spiral_sphere_gets_its_inputs() {
    const C: &str = "C_INIT_CreateSpiralSphere";
    let out = run(
        64,
        class(
            C,
            vec![
                ("m_nControlPointNumber", int(3)),
                ("m_nDensity", int(5)),
                ("m_nOverrideCP", int(2)),
                ("m_flInitialRadius", dbl(10.0)),
                ("m_flInitialSpeedMax", dbl(4.0)),
            ],
        ),
    );
    assert_eq!(keys(&out), ["_class", "m_TransformInput", "m_flDensity", "m_flInitialRadius", "m_flInitialSpeedMin", "m_flInitialSpeedMax"]);
    let t = out.get("m_TransformInput").unwrap();
    assert_eq!((t.get("m_nType"), t.get("m_nControlPoint")), (Some(&Value::String("PT_TYPE_CONTROL_POINT".into())), Some(&Value::Int(3))));
    let expect = |k: &str, component: i64, mult: f32| {
        let v = out.get(k).unwrap();
        assert_eq!(keys(v), ["m_nType", "m_nControlPoint", "m_nVectorComponent", "m_nMapType", "m_flMultFactor"], "{k}");
        assert_eq!(
            (v.get("m_nControlPoint"), v.get("m_nVectorComponent"), v.get("m_flMultFactor")),
            (Some(&Value::Int(2)), Some(&Value::Int(component)), Some(&f(mult))),
            "{k}"
        );
    };
    expect("m_flInitialRadius", 0, 10.0);
    expect("m_flDensity", 1, 5.0);
    expect("m_flInitialSpeedMin", 2, 0.0);
    expect("m_flInitialSpeedMax", 2, 4.0);
    // No members: control point 0 in a new transform input; out of range gives an invalid one.
    let out = run(64, class(C, vec![("m_nDensity", int(7))]));
    assert_eq!(keys(&out), ["_class", "m_TransformInput", "m_flDensity"]);
    assert_eq!(out.get("m_flDensity").unwrap().get("m_flLiteralValue"), Some(&f(7.0)));
    assert_eq!(out.get("m_TransformInput").unwrap().get("m_nControlPoint"), Some(&Value::Int(0)));
    let out = run(64, class(C, vec![("m_nControlPointNumber", int(-1)), ("m_TransformInput", int(9)), ("m_nOverrideCP", int(-1))]));
    assert_eq!(keys(&out), ["_class", "m_TransformInput"]);
    assert_eq!(out.get("m_TransformInput"), Some(&obj(vec![("m_nType", s("PT_TYPE_INVALID"))]).to_value()));
}

#[test]
fn the_spiral_control_point_limit_is_63() {
    const C: &str = "C_INIT_CreateSpiralSphere";
    let kind = |cp: i64| {
        let out = run(64, class(C, vec![("m_nControlPointNumber", int(cp))]));
        out.get("m_TransformInput").unwrap().get("m_nType").cloned().unwrap()
    };
    assert_eq!(kind(63), Value::String("PT_TYPE_CONTROL_POINT".into()));
    assert_eq!(kind(64), Value::String("PT_TYPE_INVALID".into()));
}

#[test]
fn max_velocity_override_becomes_a_control_point_input() {
    const C: &str = "C_OP_MaxVelocity";
    let out = run(65, class(C, vec![("m_flMaxVelocity", dbl(100.0)), ("m_nOverrideCP", int(4)), ("m_nOverrideCPField", int(1))]));
    // The misspelt removal leaves the field key.
    assert_eq!(keys(&out), ["_class", "m_flMaxVelocity", "m_nOverrideCPField"]);
    let v = out.get("m_flMaxVelocity").unwrap();
    assert_eq!(keys(v), ["m_nType", "m_nControlPoint", "m_nVectorComponent"]);
    assert_eq!((v.get("m_nControlPoint"), v.get("m_nVectorComponent")), (Some(&Value::Int(4)), Some(&Value::Int(1))));
    let out = run(65, class(C, vec![("m_nOverrideCP", int(-1)), ("nOverrideCPField", int(1))]));
    assert_eq!(keys(&out), ["_class"]);
}

#[test]
fn lightning_points_become_path_parameters() {
    const C: &str = "C_OP_LightningSnapshotGenerator";
    let ends = |start: i64, end: i64| obj(vec![("m_nStartControlPointNumber", int(start)), ("m_nEndControlPointNumber", int(end))]).to_value();
    let out = run(66, class(C, vec![("m_nCPSnapshot", int(2)), ("m_nCPStartPnt", int(3)), ("m_nCPEndPnt", int(-1)), ("m_flOffset", dbl(8.0))]));
    assert_eq!(keys(&out), ["_class", "m_nCPSnapshot", "m_flOffset", "m_PathParams"]);
    assert_eq!(out.get("m_PathParams"), Some(&ends(3, -1)));
    // Absent points are written with their defaults.
    assert_eq!(run(66, class(C, vec![])).get("m_PathParams"), Some(&ends(0, 1)));
    // Path parameters already there keep their other members, not their ends.
    let path = obj(vec![("m_nEndControlPointNumber", int(9)), ("m_flBulge", dbl(0.5))]);
    let out = run(66, class(C, vec![("m_PathParams", path), ("m_nCPEndPnt", int(5))]));
    let path = out.get("m_PathParams").unwrap();
    assert_eq!(keys(path), ["m_nEndControlPointNumber", "m_flBulge", "m_nStartControlPointNumber"]);
    assert_eq!((path.get("m_nStartControlPointNumber"), path.get("m_nEndControlPointNumber")), (Some(&Value::Int(0)), Some(&Value::Int(5))));
}

#[test]
fn values_convert_as_tier0_reads_them() {
    let n = |v| to_int(&v);
    assert_eq!([n(s("12abc")), n(s(" -7")), n(s("99999999999")), n(s("x")), n(s(""))], [12, -7, 0, 0, 0]);
    assert_eq!([n(dbl(3.9)), n(dbl(-3.9)), n(dbl(f64::NAN)), n(dbl(3e9)), n(Node::new(WireType::True, Val::None))], [3, -3, i32::MIN, i32::MIN, 1]);
    assert_eq!(n(Node::new(WireType::Int64, Val::Int((1 << 32) + 5))), 5);
    let x = |v| to_float(&v);
    assert_eq!([x(s(" +2.5")), x(s("1e3")), x(s("2.5x")), x(int(-4)), x(obj(vec![]))], [2.5, 1000.0, 0.0, -4.0, 0.0]);
    assert_eq!(x(dbl(0.1)), 0.1f32);
    // One `+` is skipped, the rest must parse on its own.
    assert_eq!([x(s("+1")), x(s("++1")), x(s("+-1")), x(s("-+1"))], [1.0, 0.0, -1.0, 0.0]);
}

#[test]
fn only_the_game_steps_exist() {
    let mut root = system(obj(vec![]));
    assert!(matches!(step(60, &mut root, Version::V5), Err(Error::Unconvertible(Format::Vpcf(60)))));
    assert!(matches!(step(67, &mut root, Version::V5), Err(Error::Unconvertible(Format::Vpcf(67)))));
    assert!(matches!(upgrade(&mut root, Format::Vpcf(60), Version::V5), Err(Error::Unconvertible(_))));
    assert_eq!(upgrade(&mut root, Format::Vpcf(67), Version::V5).unwrap(), 0);
}
