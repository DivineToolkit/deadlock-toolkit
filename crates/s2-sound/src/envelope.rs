//! The envelope curve the compiler stores: one point per whole analysis window.

use s2_kv3::{Node, Val, Value};

use crate::info::path;
use crate::{CurvePoint, Error, Result, Sound};

/// How the compiler measures a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvelopeMode {
    /// Root mean square of every sample of every channel in the window.
    Rms,
    /// Largest absolute sample.
    Peak,
}

impl EnvelopeMode {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "RMS" => Some(EnvelopeMode::Rms),
            "Peak" => Some(EnvelopeMode::Peak),
            _ => None,
        }
    }
}

/// Window length in samples per channel, as the compiler computes it in f32: `(int)(window_ms / 1000 * rate)`.
pub fn window_samples(rate: u32, window_ms: f64) -> Result<u32> {
    let w = (window_ms as f32 / 1000.0 * rate as f32).trunc();
    if !(1.0..=i32::MAX as f32).contains(&w) {
        return Err(Error::Envelope(format!("a window of {window_ms} ms at {rate} Hz has no samples")));
    }
    Ok(w as u32)
}

/// The compiler's curve for interleaved samples in -1..1: `frames / window` points, point `k` measuring frames
/// `k*window .. (k+1)*window`. Peak: the largest absolute sample of any channel. RMS: the square root of the
/// mean over the window's frames of each frame's largest squared channel sample (summed in f64). A level not
/// above `threshold` is 0. Positions and slopes as [`curve`].
pub fn envelope_points(samples: &[f32], channels: u32, rate: u32, mode: EnvelopeMode, window_ms: f64, threshold: f64) -> Result<Vec<CurvePoint>> {
    let ch = channels as usize;
    if ch == 0 || !samples.len().is_multiple_of(ch) {
        return Err(Error::Envelope(format!("{} samples is not a whole number of {channels}-channel frames", samples.len())));
    }
    let win = window_samples(rate, window_ms)? as usize;
    let threshold = threshold as f32;
    let frames = samples.len() / ch;
    let mut ys = Vec::with_capacity(frames / win);
    for chunk in samples.chunks_exact(win * ch) {
        let level = match mode {
            EnvelopeMode::Rms => {
                let sum: f64 = chunk.chunks_exact(ch).map(|f| f64::from(f.iter().fold(0f32, |m, v| m.max(v * v)))).sum();
                (sum * (1.0 / win as f64)).sqrt() as f32
            }
            EnvelopeMode::Peak => chunk.iter().fold(0f32, |m, v| m.max(v.abs())),
        };
        ys.push(if level > threshold { level } else { 0.0 });
    }
    Ok(curve(&ys, win as u32, rate))
}

/// Points for window levels already measured: `x = (f32)(k*window) / (f32)rate`, f32 slopes to the next
/// point (0 after the last), each incoming slope the previous outgoing one.
pub fn curve(levels: &[f32], window: u32, rate: u32) -> Vec<CurvePoint> {
    let xs: Vec<f32> = (0..levels.len()).map(|k| (k as u64 * u64::from(window)) as f32 / rate as f32).collect();
    let mut points = Vec::with_capacity(levels.len());
    let mut slope_in = 0f32;
    for (k, (&y, &x)) in levels.iter().zip(&xs).enumerate() {
        let slope_out = match (levels.get(k + 1), xs.get(k + 1)) {
            (Some(y1), Some(x1)) => (y1 - y) / (x1 - x),
            _ => 0.0,
        };
        points.push(CurvePoint { x: x.into(), y: y.into(), slope_in: slope_in.into(), slope_out: slope_out.into() });
        slope_in = slope_out;
    }
    points
}

/// Samples in -1..1 from a PCM stream: 16-bit signed or 8-bit unsigned.
pub fn pcm_to_f32(data: &[u8], sixteen: bool) -> Vec<f32> {
    if sixteen {
        data.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect()
    } else {
        data.iter().map(|b| (f32::from(*b) - 128.0) / 128.0).collect()
    }
}

fn curve_value(points: &[CurvePoint]) -> (Value, Value) {
    let spline = points.iter().map(|p| {
        Value::Object(vec![
            ("x".into(), Value::Double(p.x)),
            ("y".into(), Value::Double(p.y)),
            ("m_flSlopeIncoming".into(), Value::Double(p.slope_in)),
            ("m_flSlopeOutgoing".into(), Value::Double(p.slope_out)),
        ])
    });
    let linear = || Value::String("CURVE_TANGENT_LINEAR".into());
    let tangent = Value::Object(vec![("m_nIncomingTangent".into(), linear()), ("m_nOutgoingTangent".into(), linear())]);
    (Value::Array(spline.collect()), Value::Array(vec![tangent; points.len()]))
}

impl Sound {
    /// Rebuilds the curve from interleaved samples in -1..1 at the header's rate and channels, with the stored
    /// mode, window and threshold, and sets the domain to `(f32)frames / (f32)rate` of `samples`, as the compiler does.
    /// A sound without an envelope is left alone.
    pub fn set_envelope_from(&mut self, samples: &[f32]) -> Result<()> {
        let Some(env) = self.envelope()? else { return Ok(()) };
        let info = self.info()?;
        let mode = EnvelopeMode::from_name(&env.mode).ok_or_else(|| Error::Envelope(format!("mode {:?} is not known", env.mode)))?;
        let points = envelope_points(samples, info.channels, info.rate, mode, env.window_ms, env.threshold)?;
        let frames = samples.len() / info.channels.max(1) as usize;
        self.put_curve(&points, f64::from(frames as f32 / info.rate as f32))
    }

    /// Writes `points` as the curve, in the saver's layout, with the domain ending at `duration`.
    pub fn set_envelope_points(&mut self, points: &[CurvePoint], duration: f64) -> Result<()> {
        if self.envelope()?.is_none() {
            return Err(Error::Envelope("the sound has no envelope analyzer".into()));
        }
        self.put_curve(points, duration)
    }

    fn put_curve(&mut self, points: &[CurvePoint], duration: f64) -> Result<()> {
        let (spline, tangents) = curve_value(points);
        let doc = self.ctrl_mut();
        let version = doc.header.version;
        let members = curve_members(doc)?;
        for (key, value) in [("m_spline", spline), ("m_tangents", tangents)] {
            let slot = members.iter_mut().find(|(k, _)| k == key).ok_or(Error::Field("m_curve"))?;
            slot.1 = Node::from_value(&value, version)?;
        }
        doc.set_number(&path(&["m_pEnvelopeAnalyzer", "m_curve", "m_vDomainMaxs"]).index(0), duration.into())?;
        Ok(())
    }

    /// Whether the stored curve is what [`Sound::set_envelope_from`] gives for `samples`.
    pub fn envelope_matches(&self, samples: &[f32]) -> Result<bool> {
        let mut copy = self.clone();
        copy.set_envelope_from(samples)?;
        Ok(copy.envelope()? == self.envelope()?)
    }
}

fn curve_members(doc: &mut s2_kv3::Document) -> Result<&mut Vec<(String, Node)>> {
    let missing = || Error::Field("m_curve");
    let Val::Object(root) = &mut doc.root.value else { return Err(missing()) };
    let (_, env) = root.iter_mut().find(|(k, _)| k == "m_pEnvelopeAnalyzer").ok_or_else(missing)?;
    let Val::Object(env) = &mut env.value else { return Err(missing()) };
    let (_, curve) = env.iter_mut().find(|(k, _)| k == "m_curve").ok_or_else(missing)?;
    match &mut curve.value {
        Val::Object(m) => Ok(m),
        _ => Err(missing()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rms_and_peak_per_whole_window() {
        // 2 channels, 10 Hz, 100 ms windows: one frame per window; RMS takes each frame's loudest channel.
        let s = [0.5, -0.5, 0.3, 0.4, 0.001, 0.0, 0.9];
        assert!(envelope_points(&s, 2, 10, EnvelopeMode::Rms, 100.0, 0.01).is_err());
        let p = envelope_points(&s[..6], 2, 10, EnvelopeMode::Rms, 100.0, 0.01).unwrap();
        let ys: Vec<f32> = p.iter().map(|p| p.y as f32).collect();
        assert_eq!(ys, [0.5, 0.4, 0.0]);
        let p = envelope_points(&s[..6], 2, 10, EnvelopeMode::Peak, 100.0, 0.01).unwrap();
        assert_eq!(p.iter().map(|p| p.y as f32).collect::<Vec<_>>(), [0.5, 0.4, 0.0]);
        assert_eq!(p.iter().map(|p| p.x as f32).collect::<Vec<_>>(), [0.0, 0.1, 0.2]);
        assert_eq!((p[0].slope_in, p[2].slope_out), (0.0, 0.0));
        assert_eq!(p[1].slope_in, p[0].slope_out);
        // A partial window at the end has no point.
        assert_eq!(envelope_points(&[0.5; 5], 1, 20, EnvelopeMode::Rms, 100.0, 0.0).unwrap().len(), 2);
    }

    #[test]
    fn a_level_equal_to_the_threshold_is_zero() {
        let level = |v: f32, threshold: f64| envelope_points(&[v, v], 1, 20, EnvelopeMode::Peak, 100.0, threshold).unwrap()[0].y;
        assert_eq!((level(0.5, 0.5), level(0.5, 0.25), level(0.5, 0.5000001)), (0.0, 0.5, 0.0));
        let rms = envelope_points(&[0.5, 0.5], 1, 20, EnvelopeMode::Rms, 100.0, 0.5).unwrap();
        assert_eq!(rms[0].y, 0.0);
    }

    #[test]
    fn x_is_the_sample_position_over_the_rate_in_f32() {
        // Past 2^24 samples the position rounds in f32, as the compiler's does.
        let c = curve(&[0.0; 7610], 2205, 44100);
        assert_eq!(c[7609].x, 380.4499816894531);
        assert!(window_samples(44100, 0.0).is_err());
        assert_eq!((window_samples(44100, 50.0).unwrap(), window_samples(22050, 20.0).unwrap(), window_samples(11025, 20.0).unwrap()), (2205, 441, 220));
    }

    #[test]
    fn pcm_bytes_become_floats() {
        assert_eq!(pcm_to_f32(&[0x00, 0x80, 0xff, 0x7f], true), [-1.0, 32767.0 / 32768.0]);
        assert_eq!(pcm_to_f32(&[0, 128, 255], false), [-1.0, 0.0, 127.0 / 128.0]);
    }
}
