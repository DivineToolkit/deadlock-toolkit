mod common;

use common::*;
use s2_kv3::{Guid, Value, Version};
use s2_particle::{Error, Format, List, ParticleFile};

fn sphere_file(format: Format) -> Vec<u8> {
    let min = obj(vec![("m_nType", s("PVEC_TYPE_LITERAL")), ("m_vLiteralValue", arr(vec![dbl(1.0), dbl(50.0), dbl(2.0)]))]);
    let init = class("C_INIT_CreateWithinSphereTransform", vec![("m_LocalCoordinateSystemSpeedMin", min)]);
    file(definition(vec![("m_nBehaviorVersion", int(12)), ("m_Initializers", typed_objects(vec![init]))]), Version::V4, format)
}

fn local_speed(p: &ParticleFile) -> Value {
    let f = p.system().functions(List::Initializers).first().and_then(|e| e.function());
    let v = f.and_then(|f| f.get("m_LocalCoordinateSystemSpeedMin")).map(|n| n.to_value());
    v.and_then(|v| v.get("m_vLiteralValue").cloned()).unwrap_or(Value::Null)
}

#[test]
fn upgrading_runs_the_converters_and_marks_the_current_format() {
    let mut p = ParticleFile::read(&sphere_file(Format::Vpcf(61))).unwrap();
    let up = p.upgrade().unwrap();
    assert_eq!((up.from, up.objects), (Format::Vpcf(61), 1));
    assert_eq!(p.format(), Format::CURRENT);
    assert_eq!(local_speed(&p), Value::Array(vec![Value::Double(1.0), Value::Double(-50.0), Value::Double(2.0)]));
    let again = ParticleFile::read(&p.write().unwrap()).unwrap();
    assert_eq!((again.format(), again.kv3_version()), (Format::CURRENT, Version::V4));
    assert_eq!(local_speed(&again), local_speed(&p));
    // Converting is done once: the current format has no step.
    let mut q = again.clone();
    assert_eq!(q.upgrade().unwrap().objects, 0);
    assert_eq!(q.document(), again.document());
    // The same tree written as vpcf63 is past the 61 step and stays as it is.
    let mut r = ParticleFile::read(&sphere_file(Format::Vpcf(63))).unwrap();
    r.upgrade().unwrap();
    assert_eq!(local_speed(&r), Value::Array(vec![Value::Double(1.0), Value::Double(50.0), Value::Double(2.0)]));
}

#[test]
fn formats_the_engine_cannot_convert_are_refused_and_left_alone() {
    for format in [Format::Vpcf(60), Format::Unknown(Guid::GENERIC)] {
        let bytes = sphere_file(format);
        let mut p = ParticleFile::read(&bytes).unwrap();
        assert!(matches!(p.upgrade(), Err(Error::Unconvertible(f)) if f == format));
        assert_eq!(p.write().unwrap(), bytes);
    }
}

#[test]
fn a_file_keeps_its_format_until_it_is_upgraded() {
    let path = obj(vec![("m_nMidControlPointNumber", int(7)), ("m_flBulge", dbl(0.5))]);
    let bolt = class("C_OP_LightningSnapshotGenerator", vec![("m_PathParams", path), ("m_bSaveOffset", int(1))]);
    let bytes = |format| file(definition(vec![("m_PreEmissionOperators", typed_objects(vec![bolt.clone()]))]), Version::V5, format);
    let old = ParticleFile::read(&bytes(Format::Vpcf(66))).unwrap();
    assert_eq!(old.write().unwrap(), bytes(Format::Vpcf(66)));
    // What only vpcf67 has is written back as it was.
    let mut new = ParticleFile::read(&bytes(Format::Vpcf(67))).unwrap();
    assert_eq!(new.upgrade().unwrap().objects, 0);
    assert_eq!(new.write().unwrap(), bytes(Format::Vpcf(67)));
}

#[cfg(feature = "schema")]
#[test]
fn an_upgraded_bolt_reads_and_renumbers_its_points() {
    let bolt = class("C_OP_LightningSnapshotGenerator", vec![("m_nCPSnapshot", int(2)), ("m_nCPStartPnt", int(3)), ("m_nCPEndPnt", int(4))]);
    let root = definition(vec![("m_PreEmissionOperators", typed_objects(vec![bolt]))]);
    let mut p = ParticleFile::read(&file(root, Version::V5, Format::Vpcf(66))).unwrap();
    p.upgrade().unwrap();
    p.renumber_points(&[(3, 13), (4, 14)]).unwrap();
    let again = ParticleFile::read(&p.write().unwrap()).unwrap();
    let path = again.system().functions(List::PreEmission)[0].function().unwrap().get("m_PathParams").unwrap().to_value();
    let end = |k: &str| path.get(k).cloned();
    assert_eq!((end("m_nStartControlPointNumber"), end("m_nEndControlPointNumber")), (Some(Value::Int(13)), Some(Value::Int(14))));
}

#[cfg(feature = "schema")]
#[test]
fn the_typed_view_needs_the_current_format() {
    use s2_particle::typed::ValueError;

    let mut p = ParticleFile::read(&sphere_file(Format::Vpcf(61))).unwrap();
    let not_current = |e: ValueError| matches!(e, ValueError::NotCurrent(Format::Vpcf(61)));
    assert!(not_current(p.system().typed().unwrap_err()));
    assert!(not_current(p.system().functions(List::Initializers)[0].function().unwrap().typed().unwrap_err()));
    assert!(not_current(p.definition_mut().unwrap_err()));
    assert!(not_current(p.function_mut(List::Initializers, 0).unwrap_err()));
    assert!(not_current(p.insert_function(List::Operators, 0, "C_OP_Decay").unwrap_err()));
    assert!(not_current(p.remove_function(List::Initializers, 0).unwrap_err()));
    p.upgrade().unwrap();
    let f = p.function_mut(List::Initializers, 0).unwrap();
    assert!(f.as_ref().get("m_LocalCoordinateSystemSpeedMin").unwrap().is_some());
}
