use s2_kv3::{DecodeOptions, Document};
use s2_resource::rerl::{self, ExtRef};
use s2_resource::{FourCC, Resource, ResourceBuf};

use crate::info::{read_envelope, read_info};
use crate::{Envelope, Error, Issue, Result, SoundInfo};

/// The only resource version the loader reads without its legacy path.
pub const SOUND_VERSION: u16 = 5;

/// The container class of a sound with its own stream.
pub const DEFAULT_CONTAINER: &str = "CVoiceContainerDefault";

pub(crate) const CTRL: FourCC = FourCC(*b"CTRL");

/// Largest stream read or written: the stream offset and size are 32-bit, the file stays below 2 GiB.
pub const MAX_STREAM: u64 = i32::MAX as u64;

/// Memory bounds for reading; build with [`Limits::new`] or `Limits::default()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// Heap the KV3 decoder may use for one block.
    pub max_kv3_heap: u64,
    /// Largest stream accepted.
    pub max_stream: u64,
}

impl Limits {
    pub const fn new(max_kv3_heap: u64, max_stream: u64) -> Self {
        Limits { max_kv3_heap, max_stream }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Limits::new(s2_kv3::DEFAULT_MAX_HEAP, MAX_STREAM)
    }
}

/// A compiled sound (`vsnd_c`): container, `CTRL` document and audio stream, written back byte for byte.
#[derive(Debug, Clone)]
pub struct Sound {
    // Blocks without the stream; CTRL holds the parsed bytes until the document changes.
    buf: ResourceBuf,
    ctrl_index: usize,
    ctrl: Document,
    parsed: Document,
    rerl: Option<Vec<u8>>,
    stream: Vec<u8>,
    offset: Option<(u32, usize)>,
}

impl Sound {
    pub fn parse(bytes: &[u8]) -> Result<Sound> {
        Self::parse_with(bytes, Limits::default())
    }

    pub fn parse_with(bytes: &[u8], limits: Limits) -> Result<Sound> {
        let res = Resource::parse(bytes)?;
        if res.version() != SOUND_VERSION {
            return Err(Error::Version(res.version()));
        }
        // The engine reads the stream from the size field, wherever the blocks end.
        let field = res.header().size;
        let end = res.header().end();
        let stream = bytes.get(field as usize..).unwrap_or_default();
        if stream.len() as u64 > limits.max_stream {
            return Err(Error::TooLarge { what: "stream bytes", len: stream.len() as u64, max: limits.max_stream });
        }
        let (ctrl_index, ctrl_bytes) = res.find(CTRL).ok_or(Error::MissingBlock(CTRL))?;
        let options = DecodeOptions { max_heap_bytes: Some(limits.max_kv3_heap), ..Default::default() };
        let ctrl = s2_kv3::decode_with(ctrl_bytes, options)?;
        let mut buf = res.to_buf();
        buf.set_tail(Vec::new());
        Ok(Sound {
            buf,
            ctrl_index,
            parsed: ctrl.clone(),
            ctrl,
            rerl: res.find(FourCC::RERL).map(|(_, b)| b.to_vec()),
            stream: stream.to_vec(),
            offset: (field as usize != end).then_some((field, end)),
        })
    }

    pub fn version(&self) -> u16 {
        self.buf.version()
    }

    /// `_class` of the container, empty when it has none.
    pub fn class(&self) -> &str {
        self.ctrl
            .get(&s2_kv3::Path::root().key("_class"))
            .and_then(|n| match n.value {
                s2_kv3::Val::String(s) => Some(s.as_str()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// Whether this sound plays a stream of its own; other containers play the sounds they name.
    pub fn has_stream(&self) -> bool {
        self.class() == DEFAULT_CONTAINER
    }

    pub fn info(&self) -> Result<SoundInfo> {
        read_info(&self.ctrl)
    }

    pub fn envelope(&self) -> Result<Option<Envelope>> {
        read_envelope(&self.ctrl)
    }

    /// The audio: from the size field to the end of the file.
    pub fn stream(&self) -> &[u8] {
        &self.stream
    }

    /// The size field and the blocks' end when they differ. The engine reads the stream from the size field;
    /// [`Sound::to_bytes`] writes it where the blocks end, as Valve's files have it.
    pub fn stream_offset(&self) -> Option<(u32, usize)> {
        self.offset
    }

    /// The other resources a container names (its `RERL` block), empty when it has none.
    pub fn references(&self) -> Result<Vec<ExtRef>> {
        Ok(match &self.rerl {
            Some(b) => rerl::read(b)?,
            None => Vec::new(),
        })
    }

    pub fn ctrl(&self) -> &Document {
        &self.ctrl
    }

    /// Edits here are written by [`Sound::to_bytes`], which refuses a rate or channel count that disagrees with
    /// the MP3 frames; [`Sound::to_bytes_unchecked`] writes it anyway. The typed setters keep the fields consistent.
    pub fn ctrl_mut(&mut self) -> &mut Document {
        &mut self.ctrl
    }

    pub(crate) fn set_stream(&mut self, stream: Vec<u8>) {
        self.stream = stream;
    }

    /// The file: the original bytes when nothing changed and the stream was at the blocks' end, else the blocks in Valve's layout with the stream at the size field.
    /// An edited header whose rate or channel count differs from the stream's is refused: the engine logs it and
    /// decodes at the stream's values, so the file would not say what plays.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.ctrl != self.parsed && self.has_stream() {
            for issue in self.check_stream()?.issues {
                match issue {
                    Issue::Rate { header, stream } => return Err(Error::HeaderDisagrees { field: "m_nRate", header, stream }),
                    Issue::Channels { header, stream } => return Err(Error::HeaderDisagrees { field: "m_nChannels", header, stream }),
                    _ => {}
                }
            }
        }
        self.to_bytes_unchecked()
    }

    /// As [`Sound::to_bytes`], without the rate and channel check: for writing a header as the caller built it.
    pub fn to_bytes_unchecked(&self) -> Result<Vec<u8>> {
        let mut buf = self.buf.clone();
        if self.ctrl != self.parsed {
            buf.replace(self.ctrl_index, self.ctrl.encode()?)?;
        }
        buf.set_tail(self.stream.clone());
        Ok(buf.encode())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{ctrl, file, obj, pcm16_file};
    use crate::Format;
    use s2_kv3::{Path, Value};

    #[test]
    fn reads_the_header_and_writes_the_same_bytes() {
        let f = pcm16_file(2, 10);
        let s = Sound::parse(&f).unwrap();
        assert_eq!(s.to_bytes().unwrap(), f);
        let i = s.info().unwrap();
        assert_eq!((i.format, i.rate, i.channels, i.sample_count, i.loop_start, i.loop_end, i.streaming_size), (Format::Pcm16, 44100, 2, 10, -1, 0, 40));
        assert_eq!(i.duration, f64::from((10.0f64 / 44100.0) as f32));
        assert_eq!(s.stream().len(), 40);
        assert_eq!((s.class(), s.has_stream(), s.version()), ("CVoiceContainerDefault", true, 5));
        let e = s.envelope().unwrap().unwrap();
        assert_eq!((e.mode.as_str(), e.window_ms, e.points.len(), e.domain_max), ("RMS", 20.0, 2, [i.duration, 1.0]));
        assert_eq!(e.tangents[0].0, "CURVE_TANGENT_LINEAR");
    }

    #[test]
    fn the_stream_starts_at_the_size_field() {
        let f = pcm16_file(1, 3);
        let s = Sound::parse(&f).unwrap();
        let field = u32::from_le_bytes([f[0], f[1], f[2], f[3]]) as usize;
        assert_eq!(&f[field..], s.stream());
    }

    #[test]
    fn other_versions_and_missing_blocks_are_refused() {
        let mut f = pcm16_file(1, 3);
        for v in [4u16, 6] {
            f[6..8].copy_from_slice(&v.to_le_bytes());
            assert!(matches!(Sound::parse(&f), Err(Error::Version(x)) if x == v));
        }
        let mut buf = ResourceBuf::new(5);
        buf.push(FourCC::DATA, Vec::new()).unwrap();
        assert!(matches!(Sound::parse(&buf.encode()), Err(Error::MissingBlock(CTRL))));
    }

    #[test]
    fn a_size_field_away_from_the_blocks_end_is_read_from_the_field_and_written_at_the_end() {
        // Padding between the blocks and the stream, as other writers leave it: the engine reads from the field.
        let f = pcm16_file(1, 4);
        let end = u32::from_le_bytes([f[0], f[1], f[2], f[3]]);
        let mut padded = f[..end as usize].to_vec();
        padded.extend([0; 4]);
        padded.extend(&f[end as usize..]);
        padded[..4].copy_from_slice(&(end + 4).to_le_bytes());
        let s = Sound::parse(&padded).unwrap();
        assert_eq!(s.stream(), &f[end as usize..]);
        assert_eq!(s.stream_offset(), Some((end + 4, end as usize)));
        assert_eq!(s.check_stream().unwrap().issues, vec![Issue::StreamOffset { field: end + 4, end: end as usize }]);
        assert_eq!(s.to_bytes().unwrap(), f);
        assert_eq!(Sound::parse(&f).unwrap().stream_offset(), None);
        // A field inside the blocks: the engine reads block bytes as audio, so does the reader.
        let mut inside = f.clone();
        inside[..4].copy_from_slice(&(end - 2).to_le_bytes());
        let s = Sound::parse(&inside).unwrap();
        assert_eq!(s.stream(), &f[end as usize - 2..]);
        assert_eq!(s.stream_offset(), Some((end - 2, end as usize)));
    }

    #[test]
    fn an_edit_re_encodes_ctrl_and_moves_the_stream() {
        let f = pcm16_file(1, 4);
        let mut s = Sound::parse(&f).unwrap();
        let at: Path = "m_vSound.m_nLoopStart".parse().unwrap();
        s.ctrl_mut().set_number(&at, 0i64.into()).unwrap();
        let out = s.to_bytes().unwrap();
        assert_ne!(out, f);
        let again = Sound::parse(&out).unwrap();
        assert_eq!(again.info().unwrap().loop_start, 0);
        assert_eq!(again.stream(), s.stream());
        // Back to the parsed value: the parsed bytes again.
        s.ctrl_mut().set_number(&at, (-1i64).into()).unwrap();
        assert_eq!(s.to_bytes().unwrap(), f);
    }

    #[test]
    fn a_header_that_disagrees_with_the_frames_is_not_written() {
        let mp3 = crate::mp3::tests::lame_stream(true, 3, 576, 0);
        let f = file(&ctrl("MP3", 44100, 1, 3 * 1152 - 576, -1, 0, mp3.len() as u64), &mp3);
        let mut s = Sound::parse(&f).unwrap();
        let (rate, channels): (Path, Path) = ("m_vSound.m_nRate".parse().unwrap(), "m_vSound.m_nChannels".parse().unwrap());
        s.ctrl_mut().set_number(&rate, 22050i64.into()).unwrap();
        assert!(matches!(s.to_bytes(), Err(Error::HeaderDisagrees { field: "m_nRate", header: 22050, stream: 44100 })));
        assert_eq!(Sound::parse(&s.to_bytes_unchecked().unwrap()).unwrap().info().unwrap().rate, 22050);
        s.ctrl_mut().set_number(&rate, 44100i64.into()).unwrap();
        s.ctrl_mut().set_number(&channels, 2u64.into()).unwrap();
        assert!(matches!(s.to_bytes(), Err(Error::HeaderDisagrees { field: "m_nChannels", header: 2, stream: 1 })));
        s.ctrl_mut().set_number(&channels, 1u64.into()).unwrap();
        assert!(s.to_bytes().is_ok());
    }

    #[test]
    fn format_may_be_a_name_or_a_number() {
        let with = |f: Value| {
            let mut v = ctrl("MP3", 44100, 1, 0, -1, 0, 0);
            if let Value::Object(m) = &mut v {
                if let Value::Object(snd) = &mut m[1].1 {
                    snd[1].1 = f;
                }
            }
            Sound::parse(&file(&v, b"")).unwrap()
        };
        assert_eq!(with(Value::Int(0)).info().unwrap().format, Format::Pcm16);
        assert!(matches!(with(Value::String("OGG".into())).info(), Err(Error::Format(n)) if n == "OGG"));
    }

    #[test]
    fn a_container_without_a_stream_reads_its_references() {
        let v = obj(vec![("_class", Value::String("CVoiceContainerSelector".into()))]);
        let mut buf = ResourceBuf::new(5);
        buf.push(FourCC::RERL, rerl::write(&[ExtRef::named("sounds/a.vsnd")])).unwrap();
        buf.push(FourCC::DATA, Vec::new()).unwrap();
        buf.push(CTRL, crate::testutil::kv3(&v)).unwrap();
        let f = buf.encode();
        let s = Sound::parse(&f).unwrap();
        assert!(!s.has_stream());
        assert_eq!(s.references().unwrap()[0].name, "sounds/a.vsnd");
        assert!(matches!(s.info(), Err(Error::NotTable("m_vSound"))));
        assert_eq!(s.to_bytes().unwrap(), f);
    }

    #[test]
    fn out_of_range_fields_are_errors() {
        let v = ctrl("PCM16", -5, 1, 0, -1, 0, 0);
        let s = Sound::parse(&file(&v, b"")).unwrap();
        assert!(matches!(s.info(), Err(Error::Range { field: "m_nRate", value: -5 })));
    }

    #[test]
    fn limits_bound_the_stream() {
        let f = pcm16_file(1, 8);
        assert!(matches!(Sound::parse_with(&f, Limits::new(1 << 20, 8)), Err(Error::TooLarge { len: 16, max: 8, .. })));
    }

    #[test]
    fn never_panics_on_damaged_files() {
        let f = pcm16_file(2, 6);
        for n in 0..f.len() {
            let _ = Sound::parse(&f[..n]).map(|s| (s.info().ok(), s.envelope().ok(), s.to_bytes().ok()));
        }
        for at in 0..f.len() {
            for b in [0x00, 0x7f, 0xff] {
                let mut g = f.clone();
                g[at] = b;
                let _ = Sound::parse(&g).map(|s| (s.info().ok(), s.envelope().ok(), s.to_bytes().ok()));
            }
        }
    }
}
