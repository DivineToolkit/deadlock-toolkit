use std::fmt;

use s2_kv3::{Document, NodeRef, Path};

use crate::{Error, Result};

/// `m_nFormat`, as the engine's enum numbers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Pcm16,
    Pcm8,
    Mp3,
    /// Loads, but the engine makes no audio source for it in this build.
    Adpcm,
}

impl Format {
    pub fn code(self) -> u8 {
        match self {
            Format::Pcm16 => 0,
            Format::Pcm8 => 1,
            Format::Mp3 => 2,
            Format::Adpcm => 3,
        }
    }

    pub fn from_code(code: i64) -> Option<Self> {
        Some(match code {
            0 => Format::Pcm16,
            1 => Format::Pcm8,
            2 => Format::Mp3,
            3 => Format::Adpcm,
            _ => return None,
        })
    }

    /// The name stored in `m_nFormat`.
    pub fn name(self) -> &'static str {
        match self {
            Format::Pcm16 => "PCM16",
            Format::Pcm8 => "PCM8",
            Format::Mp3 => "MP3",
            Format::Adpcm => "ADPCM",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Format::Pcm16, Format::Pcm8, Format::Mp3, Format::Adpcm].into_iter().find(|f| f.name() == name)
    }

    /// Whether the engine makes an audio source for it.
    pub fn plays(self) -> bool {
        self != Format::Adpcm
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The `m_vSound` fields the engine reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundInfo {
    pub format: Format,
    pub rate: u32,
    pub channels: u32,
    /// Per channel, without encoder delay and padding.
    pub sample_count: u32,
    /// Seconds; the compiler stores `(f32)(count / rate)` widened.
    pub duration: f64,
    /// -1 for a one-shot.
    pub loop_start: i32,
    /// 0 for no end point.
    pub loop_end: i32,
    /// Stream bytes the engine reads from the stream offset.
    pub streaming_size: u32,
}

impl SoundInfo {
    pub fn loops(&self) -> bool {
        self.loop_start >= 0
    }

    /// Samples the engine plays before looping or stopping: the loop end clamps to the count.
    pub fn played_samples(&self) -> u32 {
        match u32::try_from(self.loop_end) {
            Ok(end) if end != 0 => end.saturating_add(1).min(self.sample_count),
            _ => self.sample_count,
        }
    }
}

/// `m_nSampleCount / m_nRate` rounded to f32 and widened, as the compiler writes `m_flDuration`.
pub fn duration_of(sample_count: u32, rate: u32) -> f64 {
    if rate == 0 {
        return 0.0;
    }
    f64::from((f64::from(sample_count) / f64::from(rate)) as f32)
}

/// One point of the envelope curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurvePoint {
    pub x: f64,
    pub y: f64,
    pub slope_in: f64,
    pub slope_out: f64,
}

/// `m_pEnvelopeAnalyzer`: the compiler's loudness curve over the sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    pub class: String,
    /// `m_bRegenerateCurveOnCompile`, absent in older files.
    pub regenerate: Option<bool>,
    /// `RMS` or `Peak`.
    pub mode: String,
    pub window_ms: f64,
    pub threshold: f64,
    pub points: Vec<CurvePoint>,
    /// `(incoming, outgoing)` per point, `CURVE_TANGENT_LINEAR` in every game file.
    pub tangents: Vec<(String, String)>,
    pub domain_min: [f64; 2],
    pub domain_max: [f64; 2],
}

pub(crate) fn path(parts: &[&str]) -> Path {
    parts.iter().fold(Path::root(), |p, k| p.key(*k))
}

pub(crate) fn number(doc: &Document, parts: &[&str], name: &'static str) -> Result<f64> {
    doc.get(&path(parts)).and_then(|n| n.as_f64()).ok_or(Error::Field(name))
}

pub(crate) fn int(doc: &Document, parts: &[&str], name: &'static str) -> Result<i64> {
    let n = doc.get(&path(parts)).ok_or(Error::Field(name))?;
    n.as_i64().or_else(|| n.as_u64().map(|u| u as i64)).ok_or(Error::Field(name))
}

fn ranged<T: TryFrom<i64>>(v: i64, field: &'static str) -> Result<T> {
    T::try_from(v).map_err(|_| Error::Range { field, value: v.into() })
}

/// `m_vSound` read from a CTRL document.
pub(crate) fn read_info(doc: &Document) -> Result<SoundInfo> {
    let s = |k: &'static str| ["m_vSound", k];
    if !matches!(doc.get(&path(&["m_vSound"])).map(|n| n.ty), Some(s2_kv3::WireType::Object)) {
        return Err(Error::NotTable("m_vSound"));
    }
    let f = doc.get(&path(&s("m_nFormat"))).ok_or(Error::Field("m_nFormat"))?;
    let format = match (f.as_str(), f.as_i64()) {
        (Some(name), _) => Format::from_name(name).ok_or_else(|| Error::Format(name.to_owned()))?,
        (None, Some(code)) => Format::from_code(code).ok_or_else(|| Error::Format(code.to_string()))?,
        _ => return Err(Error::Field("m_nFormat")),
    };
    Ok(SoundInfo {
        format,
        rate: ranged(int(doc, &s("m_nRate"), "m_nRate")?, "m_nRate")?,
        channels: ranged(int(doc, &s("m_nChannels"), "m_nChannels")?, "m_nChannels")?,
        sample_count: ranged(int(doc, &s("m_nSampleCount"), "m_nSampleCount")?, "m_nSampleCount")?,
        duration: number(doc, &s("m_flDuration"), "m_flDuration")?,
        loop_start: ranged(int(doc, &s("m_nLoopStart"), "m_nLoopStart")?, "m_nLoopStart")?,
        loop_end: ranged(int(doc, &s("m_nLoopEnd"), "m_nLoopEnd")?, "m_nLoopEnd")?,
        streaming_size: ranged(int(doc, &s("m_nStreamingSize"), "m_nStreamingSize")?, "m_nStreamingSize")?,
    })
}

fn pair(n: Option<NodeRef<'_>>, name: &'static str) -> Result<[f64; 2]> {
    let n = n.ok_or(Error::Field(name))?;
    let v: Vec<f64> = n.items().map(|i| i.as_f64()).collect::<Option<_>>().ok_or(Error::Field(name))?;
    match v[..] {
        [a, b] => Ok([a, b]),
        _ => Err(Error::Field(name)),
    }
}

/// `m_pEnvelopeAnalyzer`, `None` when it is null or absent.
pub(crate) fn read_envelope(doc: &Document) -> Result<Option<Envelope>> {
    let e = ["m_pEnvelopeAnalyzer"];
    match doc.get(&path(&e)) {
        None => return Ok(None),
        Some(n) if n.ty == s2_kv3::WireType::Null => return Ok(None),
        Some(n) if n.ty != s2_kv3::WireType::Object => return Err(Error::NotTable("m_pEnvelopeAnalyzer")),
        Some(_) => {}
    }
    let at = |k: &str| doc.get(&path(&["m_pEnvelopeAnalyzer", k]));
    let curve = |k: &str| doc.get(&path(&["m_pEnvelopeAnalyzer", "m_curve", k]));
    let text = |k: &str| at(k).and_then(|n| n.as_str().map(str::to_owned));
    let spline = curve("m_spline").ok_or(Error::Field("m_curve.m_spline"))?;
    let mut points = Vec::with_capacity(spline.len());
    for p in spline.items() {
        let get = |k: &str| p.members().find(|(n, _)| *n == k).and_then(|(_, v)| v.as_f64());
        let (Some(x), Some(y), Some(slope_in), Some(slope_out)) = (get("x"), get("y"), get("m_flSlopeIncoming"), get("m_flSlopeOutgoing")) else {
            return Err(Error::Field("m_curve.m_spline"));
        };
        points.push(CurvePoint { x, y, slope_in, slope_out });
    }
    let mut tangents = Vec::new();
    if let Some(t) = curve("m_tangents") {
        for p in t.items() {
            let get = |k: &str| p.members().find(|(n, _)| *n == k).and_then(|(_, v)| v.as_str().map(str::to_owned));
            let (Some(i), Some(o)) = (get("m_nIncomingTangent"), get("m_nOutgoingTangent")) else {
                return Err(Error::Field("m_curve.m_tangents"));
            };
            tangents.push((i, o));
        }
    }
    Ok(Some(Envelope {
        class: text("_class").unwrap_or_default(),
        regenerate: at("m_bRegenerateCurveOnCompile").and_then(|n| n.as_bool()),
        mode: text("m_mode").ok_or(Error::Field("m_mode"))?,
        window_ms: at("m_fAnalysisWindowMs").and_then(|n| n.as_f64()).ok_or(Error::Field("m_fAnalysisWindowMs"))?,
        threshold: at("m_flThreshold").and_then(|n| n.as_f64()).ok_or(Error::Field("m_flThreshold"))?,
        points,
        tangents,
        domain_min: pair(curve("m_vDomainMins"), "m_curve.m_vDomainMins")?,
        domain_max: pair(curve("m_vDomainMaxs"), "m_curve.m_vDomainMaxs")?,
    }))
}
