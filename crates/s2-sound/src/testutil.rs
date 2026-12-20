//! Hand-made sounds shaped like the game's.

use s2_kv3::{Compression, Document, Guid, Header, Node, Value, Version};
use s2_resource::{FourCC, ResourceBuf};

pub(crate) fn kv3(v: &Value) -> Vec<u8> {
    let header = Header { version: Version::V5, format: Guid::GENERIC, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 };
    Document::new(header, Node::from_value(v, Version::V5).unwrap()).encode().unwrap()
}

pub(crate) fn obj(members: Vec<(&str, Value)>) -> Value {
    Value::Object(members.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

pub(crate) fn envelope(duration: f64, ys: &[f64]) -> Value {
    let window = f64::from(0.02f32);
    let points = ys.iter().enumerate().map(|(i, y)| {
        obj(vec![
            ("x", Value::Double(f64::from((i as f64 * window) as f32))),
            ("y", Value::Double(*y)),
            ("m_flSlopeIncoming", Value::Double(0.0)),
            ("m_flSlopeOutgoing", Value::Double(0.0)),
        ])
    });
    let tangent = || {
        obj(vec![("m_nIncomingTangent", Value::String("CURVE_TANGENT_LINEAR".into())), ("m_nOutgoingTangent", Value::String("CURVE_TANGENT_LINEAR".into()))])
    };
    obj(vec![
        ("_class", Value::String("CVoiceContainerEnvelopeAnalyzer".into())),
        ("m_bRegenerateCurveOnCompile", Value::Bool(true)),
        (
            "m_curve",
            obj(vec![
                ("m_spline", Value::Array(points.collect())),
                ("m_tangents", Value::Array(ys.iter().map(|_| tangent()).collect())),
                ("m_vDomainMins", Value::Array(vec![Value::Double(0.0), Value::Double(0.0)])),
                ("m_vDomainMaxs", Value::Array(vec![Value::Double(duration), Value::Double(1.0)])),
            ]),
        ),
        ("m_mode", Value::String("RMS".into())),
        ("m_fAnalysisWindowMs", Value::Double(20.0)),
        ("m_flThreshold", Value::Double(f64::from(0.01f32))),
    ])
}

/// The newer key order: rate, format, channels, loop start, count, duration, sentences, size, seek table, loop end, header.
pub(crate) fn ctrl(format: &str, rate: i64, channels: u64, count: u64, loop_start: i64, loop_end: i64, size: u64) -> Value {
    let duration = crate::duration_of(count as u32, rate as u32);
    obj(vec![
        ("_class", Value::String("CVoiceContainerDefault".into())),
        (
            "m_vSound",
            obj(vec![
                ("m_nRate", Value::Int(rate)),
                ("m_nFormat", Value::String(format.into())),
                ("m_nChannels", if channels == 1 { Value::Int(1) } else { Value::UInt(channels) }),
                ("m_nLoopStart", Value::Int(loop_start)),
                ("m_nSampleCount", Value::UInt(count)),
                ("m_flDuration", Value::Double(duration)),
                ("m_Sentences", Value::Array(vec![])),
                ("m_nStreamingSize", Value::UInt(size)),
                ("m_nSeekTable", Value::Array(vec![])),
                ("m_nLoopEnd", Value::Int(loop_end)),
                ("m_encodedHeader", Value::Blob(vec![])),
            ]),
        ),
        ("m_pEnvelopeAnalyzer", envelope(duration, &[0.25, 0.5])),
    ])
}

/// RED2, an empty DATA and CTRL, then the stream.
pub(crate) fn file(ctrl: &Value, stream: &[u8]) -> Vec<u8> {
    let mut buf = ResourceBuf::new(5);
    buf.push(FourCC::RED2, kv3(&obj(vec![("m_InputDependencies", Value::Array(vec![]))]))).unwrap();
    buf.push(FourCC::DATA, Vec::new()).unwrap();
    buf.push(FourCC(*b"CTRL"), kv3(ctrl)).unwrap();
    buf.set_tail(stream.to_vec());
    buf.encode()
}

pub(crate) fn pcm16_file(channels: u64, count: u64) -> Vec<u8> {
    let stream: Vec<u8> = (0..count * channels * 2).map(|i| i as u8).collect();
    file(&ctrl("PCM16", 44100, channels, count, -1, 0, stream.len() as u64), &stream)
}
