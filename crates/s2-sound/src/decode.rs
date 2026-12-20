//! Samples of a stream as floats in -1..1, channels interleaved.

use crate::envelope::pcm_to_f32;
use crate::{Error, Format, Result, Sound, Stream};

/// Decoded audio.
#[derive(Debug, Clone, PartialEq)]
pub struct Pcm {
    pub samples: Vec<f32>,
    pub channels: u32,
    pub rate: u32,
}

impl Pcm {
    /// Samples per channel.
    pub fn frames(&self) -> usize {
        self.samples.len().checked_div(self.channels as usize).unwrap_or(0)
    }
}

/// Most samples (all channels) a decode may produce by default: 1 GiB of floats.
pub const MAX_DECODED: u64 = 1 << 28;

/// Decodes `stream`; MP3 needs the `decode` feature and is trimmed by its LAME delay and padding.
pub fn decode(stream: Stream<'_>, max_samples: u64) -> Result<Pcm> {
    let (data, rate, channels, sixteen) = match stream {
        Stream::Mp3(b) => return decode_mp3(b, max_samples),
        Stream::Pcm16 { data, rate, channels } => (data, rate, channels, true),
        Stream::Pcm8 { data, rate, channels } => (data, rate, channels, false),
    };
    let count = if sixteen { data.len() / 2 } else { data.len() };
    if count as u64 > max_samples {
        return Err(Error::TooLarge { what: "decoded samples", len: count as u64, max: max_samples });
    }
    Ok(Pcm { samples: pcm_to_f32(data, sixteen), channels, rate })
}

#[cfg(not(feature = "decode"))]
fn decode_mp3(_: &[u8], _: u64) -> Result<Pcm> {
    Err(Error::NoDecoder)
}

#[cfg(feature = "decode")]
fn decode_mp3(bytes: &[u8], max_samples: u64) -> Result<Pcm> {
    use symphonia_bundle_mp3::{MpaDecoder, MpaReader};
    use symphonia_core::audio::SampleBuffer;
    use symphonia_core::codecs::{Decoder, DecoderOptions};
    use symphonia_core::errors::Error as SymError;
    use symphonia_core::formats::{FormatOptions, FormatReader};
    use symphonia_core::io::MediaSourceStream;

    let fail = |e: SymError| Error::Mp3(e.to_string());
    let source = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes.to_vec())), Default::default());
    let mut reader = MpaReader::try_new(source, &FormatOptions { enable_gapless: true, ..Default::default() }).map_err(fail)?;
    let track = reader.default_track().ok_or_else(|| Error::Mp3("no track".into()))?;
    let params = track.codec_params.clone();
    let mut decoder = MpaDecoder::try_new(&params, &DecoderOptions::default()).map_err(fail)?;
    let mut out: Vec<f32> = Vec::new();
    let (mut channels, mut rate) = (params.channels.map_or(0, |c| c.count() as u32), params.sample_rate.unwrap_or(0));
    let mut buf: Option<(symphonia_core::audio::SignalSpec, SampleBuffer<f32>)> = None;
    loop {
        let packet = match reader.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(fail(e)),
        };
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // A damaged frame is skipped, as players do.
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(fail(e)),
        };
        let spec = *decoded.spec();
        (channels, rate) = (spec.channels.count() as u32, spec.rate);
        // A buffer only takes audio of its own spec and size.
        let b = match &mut buf {
            Some((s, b)) if *s == spec && b.capacity() >= decoded.capacity() * spec.channels.count() => b,
            _ => &mut buf.insert((spec, SampleBuffer::new(decoded.capacity() as u64, spec))).1,
        };
        b.copy_interleaved_ref(decoded);
        if (out.len() + b.samples().len()) as u64 > max_samples {
            return Err(Error::TooLarge { what: "decoded samples", len: (out.len() + b.samples().len()) as u64, max: max_samples });
        }
        out.extend_from_slice(b.samples());
    }
    Ok(Pcm { samples: out, channels, rate })
}

impl Sound {
    /// The stream's samples (MP3 needs the `decode` feature).
    pub fn decode(&self) -> Result<Pcm> {
        let i = self.info()?;
        let s = self.stream();
        let stream = match i.format {
            Format::Mp3 => Stream::Mp3(s),
            Format::Pcm16 => Stream::Pcm16 { data: s, rate: i.rate, channels: i.channels },
            Format::Pcm8 => Stream::Pcm8 { data: s, rate: i.rate, channels: i.channels },
            Format::Adpcm => return Err(Error::Unplayable(Format::Adpcm)),
        };
        decode(stream, MAX_DECODED)
    }
}
