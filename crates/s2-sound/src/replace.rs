use s2_kv3::{Document, Node, Number, Val, Value, WireType};

use crate::check::pcm_samples;
use crate::info::path;
use crate::{duration_of, mp3, Error, Format, Result, Sound};

/// New audio, already encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream<'a> {
    /// Layer III frames from the first byte to the last (see [`mp3::trim_tags`]); with a LAME tag the
    /// sample count is the gapless length.
    Mp3(&'a [u8]),
    /// Little-endian 16-bit samples, channels interleaved, no RIFF header.
    Pcm16 { data: &'a [u8], rate: u32, channels: u32 },
    /// Unsigned 8-bit samples, channels interleaved.
    Pcm8 { data: &'a [u8], rate: u32, channels: u32 },
}

/// What happens to the loop points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Loop {
    /// Keep both as stored; a loop start past the new end is refused. Positions that belonged to the old audio
    /// are kept as they are, so for a looping donor given other audio choose [`Loop::Points`], [`Loop::Whole`] or [`Loop::OneShot`].
    #[default]
    Keep,
    /// Plays once: start -1, end 0.
    OneShot,
    /// Loops the whole sound: start 0, end 0.
    Whole,
    /// Loops from `start`; `end` is the last sample played, 0 for none. The engine stops at the sample
    /// count when `end` is past it.
    Points { start: u32, end: u32 },
}

/// Where the envelope curve of the new stream comes from.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum EnvelopeFrom<'a> {
    /// Kept when the stream bytes are unchanged; else measured from the new audio (an MP3 needs the `decode` feature).
    /// For an MP3 this measures the decoded MP3, while the compiler measures the source it encoded from, so levels
    /// differ by 1-2 % and more on bright attacks; pass the source samples as [`EnvelopeFrom::Samples`] when you have them.
    #[default]
    Auto,
    /// The stored curve stays as it is, even if it no longer fits the audio.
    Keep,
    /// Measured from these samples: the new audio in -1..1, channels interleaved, at its own rate.
    Samples(&'a [f32]),
}

/// Options for [`Sound::replace_stream`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct Replace<'a> {
    pub loops: Loop,
    pub envelope: EnvelopeFrom<'a>,
}

impl<'a> Replace<'a> {
    pub fn new(loops: Loop) -> Self {
        Replace { loops, envelope: EnvelopeFrom::Auto }
    }

    pub fn with_envelope(mut self, envelope: EnvelopeFrom<'a>) -> Self {
        self.envelope = envelope;
        self
    }
}

/// The header values the compiler writes for a stream.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamFields {
    pub format: Format,
    pub rate: u32,
    pub channels: u32,
    pub sample_count: u32,
    pub duration: f64,
    pub streaming_size: u32,
}

/// Reads `stream` as the compiler would describe it.
pub fn stream_fields(stream: Stream<'_>) -> Result<StreamFields> {
    let (format, data, rate, channels, count) = match stream {
        Stream::Mp3(b) => {
            let l = mp3::scan(b)?;
            if l.trailing != 0 {
                return Err(Error::Mp3(format!("{} bytes after the last frame", l.trailing)));
            }
            if !l.uniform {
                return Err(Error::Mp3("frames differ in version, rate or channels".into()));
            }
            if l.lame_crc_bad() {
                return Err(Error::Mp3("the LAME tag's CRC does not hold, so its delay and padding cannot be trusted".into()));
            }
            if let Some((tag, walked)) = l.xing_frames_mismatch() {
                return Err(Error::Mp3(format!("the tag counts {tag} audio frames, the stream has {walked}")));
            }
            if l.audio_frames() == 0 {
                return Err(Error::Mp3("no audio frames".into()));
            }
            (Format::Mp3, b, l.first.rate, l.first.channels, l.gapless_samples())
        }
        Stream::Pcm16 { data, rate, channels } | Stream::Pcm8 { data, rate, channels } => {
            let format = if matches!(stream, Stream::Pcm16 { .. }) { Format::Pcm16 } else { Format::Pcm8 };
            if rate == 0 || !(1..=2).contains(&channels) {
                return Err(Error::Pcm(format!("{rate} Hz, {channels} channels: needs a rate and one or two channels")));
            }
            (format, data, rate, channels, pcm_samples(format, channels, data.len())?)
        }
    };
    let sample_count = u32::try_from(count).map_err(|_| Error::Range { field: "m_nSampleCount", value: count.into() })?;
    let streaming_size = u32::try_from(data.len()).ok().filter(|n| u64::from(*n) <= crate::MAX_STREAM);
    let streaming_size = streaming_size.ok_or(Error::TooLarge { what: "stream bytes", len: data.len() as u64, max: crate::MAX_STREAM })?;
    Ok(StreamFields { format, rate, channels, sample_count, duration: duration_of(sample_count, rate), streaming_size })
}

fn loop_points(choice: Loop, kept: (i32, i32), count: u32) -> Result<(i32, i32)> {
    let as_i32 = |v: u32, what: &str| i32::try_from(v).map_err(|_| Error::Loop(format!("{what} {v} is too large")));
    let (start, end) = match choice {
        Loop::Keep => kept,
        Loop::OneShot => (-1, 0),
        Loop::Whole => (0, 0),
        Loop::Points { start, end } => {
            if end != 0 && end <= start {
                return Err(Error::Loop(format!("end {end} must be after the start {start}")));
            }
            (as_i32(start, "start")?, as_i32(end, "end")?)
        }
    };
    if start >= 0 && start as u32 >= count {
        return Err(Error::Loop(format!("start {start} is not before the sample count {count}")));
    }
    Ok((start, end))
}

/// Header numbers the schema declares unsigned; the others are signed.
const UNSIGNED: [&str; 3] = ["m_nChannels", "m_nSampleCount", "m_nStreamingSize"];

/// The value as the saver stores it: 0 and 1 are the signed constants in either family, else 32-bit
/// (64-bit past it) in the field's schema family, a double as a double.
fn header_value(key: &str, n: Number) -> Result<Value> {
    let range = |v: i128| Error::Range { field: "m_vSound", value: v };
    let wide: i128 = match n {
        Number::Double(d) => return Ok(Value::Double(d)),
        Number::Int(i) => i.into(),
        Number::UInt(u) => u.into(),
    };
    Ok(match wide {
        0 | 1 => Value::Int(wide as i64),
        _ if UNSIGNED.contains(&key) => Value::UInt(u64::try_from(wide).map_err(|_| range(wide))?),
        _ => Value::Int(i64::try_from(wide).map_err(|_| range(wide))?),
    })
}

/// Writes `n` into `m_vSound.<key>` with the wire type the game's files have for that field and value.
fn put_number(doc: &mut Document, key: &str, n: Number) -> Result<()> {
    let version = doc.header.version;
    let missing = || Error::Field("m_vSound");
    let value = header_value(key, n)?;
    let Val::Object(root) = &mut doc.root.value else { return Err(missing()) };
    let Some((_, sound)) = root.iter_mut().find(|(k, _)| k == "m_vSound") else { return Err(missing()) };
    let Val::Object(fields) = &mut sound.value else { return Err(missing()) };
    let Some((_, node)) = fields.iter_mut().find(|(k, _)| k == key) else { return Err(missing()) };
    *node = Node::from_value(&value, version)?;
    Ok(())
}

impl Sound {
    /// Puts `stream` in place of the audio and writes every header field the compiler derives from it:
    /// format, rate, channels, gapless sample count, `(f32)` duration, streaming size, and the loop points by `opts`.
    /// A field already holding its value keeps its stored wire type; a changed one gets the type the game stores for
    /// that value in that field (a channel count of 1 is the constant `Int64One`, 2 is `UInt32`). ADPCM cannot be written: the game does not play it.
    pub fn replace_stream(&mut self, stream: Stream<'_>, opts: &Replace<'_>) -> Result<()> {
        if !self.has_stream() {
            return Err(Error::NotPlayable(self.class().to_owned()));
        }
        let old = self.info()?;
        let f = stream_fields(stream)?;
        let (loop_start, loop_end) = loop_points(opts.loops, (old.loop_start, old.loop_end), f.sample_count)?;
        let data = match stream {
            Stream::Mp3(b) | Stream::Pcm16 { data: b, .. } | Stream::Pcm8 { data: b, .. } => b,
        };
        let mut doc = self.ctrl().clone();
        let at = |k: &str| path(&["m_vSound", k]);
        if old.format != f.format {
            let p = at("m_nFormat");
            match doc.get(&p).map(|n| n.ty) {
                Some(WireType::String) => doc.set_str(&p, f.format.name())?,
                _ => doc.set_number(&p, Number::Int(f.format.code().into()))?,
            }
        }
        let mut set = |k: &str, was: Number, now: Number| -> Result<()> {
            if was != now {
                put_number(&mut doc, k, now)?;
            }
            Ok(())
        };
        set("m_nRate", old.rate.into(), f.rate.into())?;
        set("m_nChannels", old.channels.into(), f.channels.into())?;
        set("m_nSampleCount", old.sample_count.into(), f.sample_count.into())?;
        set("m_flDuration", old.duration.into(), f.duration.into())?;
        set("m_nStreamingSize", old.streaming_size.into(), f.streaming_size.into())?;
        set("m_nLoopStart", old.loop_start.into(), loop_start.into())?;
        set("m_nLoopEnd", old.loop_end.into(), loop_end.into())?;
        let same = data == self.stream();
        let decoded;
        let samples = match opts.envelope {
            EnvelopeFrom::Keep => None,
            EnvelopeFrom::Auto if same => None,
            EnvelopeFrom::Samples(s) => Some(s),
            EnvelopeFrom::Auto => match self.envelope()? {
                None => None,
                Some(_) => {
                    decoded = crate::decode(stream, crate::MAX_DECODED)?;
                    Some(decoded.samples.as_slice())
                }
            },
        };
        let mut next = self.clone();
        *next.ctrl_mut() = doc;
        if let Some(s) = samples {
            next.set_envelope_from(s)?;
        }
        next.set_stream(data.to_vec());
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp3::tests::lame_stream;
    use crate::testutil::{ctrl, file, pcm16_file};

    #[test]
    fn an_mp3_gets_the_compilers_header() {
        let mut s = Sound::parse(&pcm16_file(2, 10)).unwrap();
        let mp3 = lame_stream(true, 4, 576, 100);
        let auto = s.clone().replace_stream(Stream::Mp3(&mp3), &Replace::default());
        assert_eq!(auto.is_ok(), cfg!(feature = "decode"), "{auto:?}");
        let silence = vec![0f32; 4 * 1152 - 676];
        s.replace_stream(Stream::Mp3(&mp3), &Replace::default().with_envelope(EnvelopeFrom::Samples(&silence))).unwrap();
        let e = s.envelope().unwrap().unwrap();
        assert_eq!((e.points.len(), e.domain_max[0]), ((4 * 1152 - 676) / 882, s.info().unwrap().duration));
        assert!(e.points.iter().all(|p| p.y == 0.0));
        let i = s.info().unwrap();
        let count = 4 * 1152 - 676;
        assert_eq!((i.format, i.rate, i.channels, i.sample_count, i.streaming_size), (Format::Mp3, 44100, 1, count, mp3.len() as u32));
        assert_eq!(i.duration, f64::from((f64::from(count) / 44100.0) as f32));
        let again = Sound::parse(&s.to_bytes().unwrap()).unwrap();
        assert_eq!((again.stream(), again.info().unwrap()), (&mp3[..], i));
        assert!(again.check_stream().unwrap().issues.is_empty());
    }

    #[test]
    fn the_same_stream_gives_the_same_bytes() {
        let mp3 = lame_stream(false, 3, 576, 10);
        let f = file(&ctrl("MP3", 44100, 2, 3 * 1152 - 586, -1, 0, mp3.len() as u64), &mp3);
        let mut s = Sound::parse(&f).unwrap();
        s.replace_stream(Stream::Mp3(&mp3), &Replace::default()).unwrap();
        assert_eq!(s.to_bytes().unwrap(), f);
    }

    #[test]
    fn a_pcm_stream_measures_its_own_envelope() {
        let mut s = Sound::parse(&pcm16_file(1, 10)).unwrap();
        // Two windows of 882 samples: a loud one at half scale, a quiet one below the threshold.
        let data: Vec<u8> = (0..1764).flat_map(|i| if i < 882 { 16384i16 } else { 100 }.to_le_bytes()).collect();
        s.replace_stream(Stream::Pcm16 { data: &data, rate: 44100, channels: 1 }, &Replace::default()).unwrap();
        let e = s.envelope().unwrap().unwrap();
        let ys: Vec<f64> = e.points.iter().map(|p| p.y).collect();
        assert_eq!(ys, [0.5, 0.0]);
        assert_eq!(e.points[0].slope_out, f64::from(-0.5f32 / 0.02f32));
        assert_eq!(e.points[1].slope_in, e.points[0].slope_out);
        assert_eq!(e.domain_max[0], f64::from((1764.0f64 / 44100.0) as f32));
        let again = Sound::parse(&s.to_bytes().unwrap()).unwrap();
        assert_eq!(again.envelope().unwrap().unwrap(), e);
    }

    #[test]
    fn pcm_counts_follow_the_bytes() {
        let mut s = Sound::parse(&pcm16_file(1, 10)).unwrap();
        s.replace_stream(Stream::Pcm8 { data: &[128; 12], rate: 22050, channels: 2 }, &Replace::default()).unwrap();
        let i = s.info().unwrap();
        assert_eq!((i.format, i.rate, i.channels, i.sample_count, i.streaming_size), (Format::Pcm8, 22050, 2, 6, 12));
        assert!(s.replace_stream(Stream::Pcm16 { data: &[0; 3], rate: 44100, channels: 1 }, &Replace::default()).is_err());
        assert!(s.replace_stream(Stream::Pcm16 { data: &[0; 4], rate: 44100, channels: 3 }, &Replace::default()).is_err());
        assert!(s.replace_stream(Stream::Pcm16 { data: &[0; 4], rate: 0, channels: 1 }, &Replace::default()).is_err());
    }

    #[test]
    fn loops_are_kept_or_set_by_choice() {
        let looped = |start, end| {
            let s = vec![0u8; 200];
            Sound::parse(&file(&ctrl("PCM16", 44100, 1, 100, start, end, 200), &s)).unwrap()
        };
        let pcm = |n: usize| vec![0u8; n * 2];
        let points = |s: &Sound| (s.info().unwrap().loop_start, s.info().unwrap().loop_end);
        let mut s = looped(10, 99);
        let short = pcm(50);
        s.replace_stream(Stream::Pcm16 { data: &short, rate: 44100, channels: 1 }, &Replace::default()).unwrap();
        assert_eq!(points(&s), (10, 99));
        let tiny = pcm(5);
        assert!(matches!(s.replace_stream(Stream::Pcm16 { data: &tiny, rate: 44100, channels: 1 }, &Replace::default()), Err(Error::Loop(_))));
        for (choice, want) in [
            (Loop::OneShot, (-1, 0)),
            (Loop::Whole, (0, 0)),
            (Loop::Points { start: 2, end: 4 }, (2, 4)),
            (Loop::Points { start: 3, end: 0 }, (3, 0)),
            (Loop::Points { start: 0, end: 9 }, (0, 9)),
        ] {
            s.replace_stream(Stream::Pcm16 { data: &tiny, rate: 44100, channels: 1 }, &Replace::new(choice)).unwrap();
            assert_eq!(points(&s), want, "{choice:?}");
        }
        for bad in [Loop::Points { start: 2, end: 2 }, Loop::Points { start: 3, end: 1 }, Loop::Points { start: 5, end: 0 }] {
            assert!(s.replace_stream(Stream::Pcm16 { data: &tiny, rate: 44100, channels: 1 }, &Replace::new(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn broken_mp3_streams_are_refused() {
        let mut s = Sound::parse(&pcm16_file(1, 4)).unwrap();
        let lying = crate::mp3::tests::lame_stream_claiming(true, 2, 3, 576, 0);
        let mut bad_crc = lame_stream(true, 2, 576, 0);
        bad_crc[50] ^= 1;
        for bad in [&lying, &bad_crc] {
            assert!(matches!(s.replace_stream(Stream::Mp3(bad), &Replace::default()), Err(Error::Mp3(_))));
        }
        let mut junk = lame_stream(true, 2, 576, 0);
        junk.push(0);
        let tag_only = lame_stream(true, 0, 576, 0);
        for bad in [&b"ID3...."[..], &junk, &tag_only] {
            assert!(s.replace_stream(Stream::Mp3(bad), &Replace::default()).is_err());
        }
        assert_eq!(s.info().unwrap().format, Format::Pcm16);
    }

    fn wire(s: &Sound, key: &str) -> WireType {
        s.ctrl().get(&path(&["m_vSound", key])).unwrap().ty
    }

    #[test]
    fn a_changed_field_gets_the_wire_type_the_game_uses_for_its_value() {
        use WireType::*;
        // A mono donor stores its channel count as the constant Int64One.
        let mut s = Sound::parse(&pcm16_file(1, 10)).unwrap();
        assert_eq!(wire(&s, "m_nChannels"), Int64One);
        let stereo = vec![0u8; 80];
        s.replace_stream(Stream::Pcm16 { data: &stereo, rate: 22050, channels: 2 }, &Replace::new(Loop::Whole)).unwrap();
        let got: Vec<WireType> =
            ["m_nChannels", "m_nRate", "m_nSampleCount", "m_nStreamingSize", "m_nLoopStart", "m_nLoopEnd"].iter().map(|k| wire(&s, k)).collect();
        assert_eq!(got, [UInt32, Int32, UInt32, UInt32, Int64Zero, Int64Zero]);
        // And back to one channel, one sample, a loop from 3 to 7 is refused (count 1), a one-shot is not.
        let one = [0u8; 2];
        s.replace_stream(Stream::Pcm16 { data: &one, rate: 44100, channels: 1 }, &Replace::new(Loop::OneShot)).unwrap();
        let got: Vec<WireType> =
            ["m_nChannels", "m_nRate", "m_nSampleCount", "m_nStreamingSize", "m_nLoopStart", "m_nLoopEnd"].iter().map(|k| wire(&s, k)).collect();
        assert_eq!(got, [Int64One, Int32, Int64One, UInt32, Int32, Int64Zero]);
        let ten = vec![0u8; 20];
        s.replace_stream(Stream::Pcm16 { data: &ten, rate: 44100, channels: 1 }, &Replace::new(Loop::Points { start: 3, end: 7 })).unwrap();
        assert_eq!((wire(&s, "m_nLoopStart"), wire(&s, "m_nLoopEnd"), wire(&s, "m_nSampleCount")), (Int32, Int32, UInt32));
        // A stereo donor given mono.
        let mut s = Sound::parse(&pcm16_file(2, 10)).unwrap();
        assert_eq!(wire(&s, "m_nChannels"), UInt32);
        s.replace_stream(Stream::Pcm16 { data: &ten, rate: 44100, channels: 1 }, &Replace::default()).unwrap();
        assert_eq!(wire(&s, "m_nChannels"), Int64One);
        assert_eq!(Sound::parse(&s.to_bytes().unwrap()).unwrap().info().unwrap().channels, 1);
    }
}
