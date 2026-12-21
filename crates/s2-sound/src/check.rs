use crate::mp3::{self, Mp3Layout};
use crate::{Error, Format, Result, Sound, SoundInfo};

/// A way the header disagrees with the stream, or the stream with what the engine plays.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Issue {
    /// `m_nStreamingSize` is not the stream's length.
    StreamingSize {
        header: u32,
        stream: usize,
    },
    /// The stream does not read as its format: not Layer III frames, or PCM of a partial sample.
    BadStream(String),
    /// Bytes after the last whole frame.
    Trailing(usize),
    /// Frames differ in version, rate or channels.
    MixedFrames,
    /// The engine logs this and decodes at the stream's rate.
    Rate {
        header: u32,
        stream: u32,
    },
    Channels {
        header: u32,
        stream: u32,
    },
    /// `m_nSampleCount` is not the stream's length.
    SampleCount {
        header: u32,
        stream: u64,
    },
    /// A LAME tag whose CRC does not hold: its delay and padding cannot be trusted.
    LameCrc,
    /// The Xing/Info tag counts other audio frames than the stream has.
    XingFrames {
        tag: u32,
        stream: u32,
    },
    /// ADPCM: no audio source in this build.
    Unplayable(Format),
    /// A loop start at or past the end.
    LoopStart {
        start: i32,
        count: u32,
    },
    /// The size field is not where the blocks end; the stream is read from the field, written at the end.
    StreamOffset {
        field: u32,
        end: usize,
    },
}

/// The stream walk and every disagreement found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamCheck {
    pub mp3: Option<Mp3Layout>,
    /// Samples per channel the stream holds (gapless for MP3), when it can be told.
    pub samples: Option<u64>,
    pub issues: Vec<Issue>,
}

/// Samples per channel in a PCM stream of `len` bytes.
pub fn pcm_samples(format: Format, channels: u32, len: usize) -> Result<u64> {
    let width = match format {
        Format::Pcm16 => 2u64,
        Format::Pcm8 => 1,
        f => return Err(Error::Pcm(format!("{f} is not PCM"))),
    };
    let frame = width * u64::from(channels);
    if frame == 0 || !(len as u64).is_multiple_of(frame) {
        return Err(Error::Pcm(format!("{len} bytes is not a whole number of {channels}-channel samples")));
    }
    Ok(len as u64 / frame)
}

pub(crate) fn check(info: &SoundInfo, stream: &[u8]) -> StreamCheck {
    let mut issues = Vec::new();
    if info.streaming_size as usize != stream.len() {
        issues.push(Issue::StreamingSize { header: info.streaming_size, stream: stream.len() });
    }
    let mut layout = None;
    let samples = match info.format {
        Format::Mp3 => match mp3::scan(stream) {
            Ok(l) => {
                if l.trailing != 0 {
                    issues.push(Issue::Trailing(l.trailing));
                }
                if !l.uniform {
                    issues.push(Issue::MixedFrames);
                }
                if l.first.rate != info.rate {
                    issues.push(Issue::Rate { header: info.rate, stream: l.first.rate });
                }
                if l.first.channels != info.channels {
                    issues.push(Issue::Channels { header: info.channels, stream: l.first.channels });
                }
                if l.lame_crc_bad() {
                    issues.push(Issue::LameCrc);
                }
                if let Some((tag, stream)) = l.xing_frames_mismatch() {
                    issues.push(Issue::XingFrames { tag, stream });
                }
                let n = l.gapless_samples();
                layout = Some(l);
                Some(n)
            }
            Err(e) => {
                issues.push(Issue::BadStream(e.to_string()));
                None
            }
        },
        Format::Pcm16 | Format::Pcm8 => match pcm_samples(info.format, info.channels, stream.len()) {
            Ok(n) => Some(n),
            Err(e) => {
                issues.push(Issue::BadStream(e.to_string()));
                None
            }
        },
        Format::Adpcm => {
            issues.push(Issue::Unplayable(Format::Adpcm));
            None
        }
    };
    if let Some(n) = samples {
        if u64::from(info.sample_count) != n {
            issues.push(Issue::SampleCount { header: info.sample_count, stream: n });
        }
    }
    if info.loop_start >= 0 && info.loop_start as u32 >= info.sample_count.max(1) {
        issues.push(Issue::LoopStart { start: info.loop_start, count: info.sample_count });
    }
    StreamCheck { mp3: layout, samples, issues }
}

impl Sound {
    /// Reads the stream and compares it with the header.
    pub fn check_stream(&self) -> Result<StreamCheck> {
        if !self.has_stream() {
            return Err(Error::NotPlayable(self.class().to_owned()));
        }
        let mut c = check(&self.info()?, self.stream());
        if let Some((field, end)) = self.stream_offset() {
            c.issues.push(Issue::StreamOffset { field, end });
        }
        Ok(c)
    }

    /// The MP3 frame walk of the stream.
    pub fn mp3(&self) -> Result<Mp3Layout> {
        mp3::scan(self.stream())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp3::tests::lame_stream;
    use crate::testutil::{ctrl, file, pcm16_file};

    fn mp3_sound(count: u64, channels: u64, rate: i64) -> Sound {
        let s = lame_stream(true, 5, 576, 300);
        Sound::parse(&file(&ctrl("MP3", rate, channels, count, -1, 0, s.len() as u64), &s)).unwrap()
    }

    #[test]
    fn a_compiled_mp3_agrees_with_its_header() {
        let c = mp3_sound(5 * 1152 - 876, 1, 44100).check_stream().unwrap();
        assert_eq!((c.issues.as_slice(), c.samples), (&[][..], Some(5 * 1152 - 876)));
        assert_eq!(c.mp3.unwrap().frames, 6);
    }

    #[test]
    fn disagreements_are_listed() {
        let c = mp3_sound(5 * 1152, 2, 22050).check_stream().unwrap();
        assert_eq!(
            c.issues,
            [Issue::Rate { header: 22050, stream: 44100 }, Issue::Channels { header: 2, stream: 1 }, Issue::SampleCount { header: 5760, stream: 4884 }]
        );
    }

    #[test]
    fn a_damaged_tag_is_reported() {
        use crate::mp3::tests::lame_stream_claiming;
        let sound = |s: &[u8]| Sound::parse(&file(&ctrl("MP3", 44100, 1, 5 * 1152 - 876, -1, 0, s.len() as u64), s)).unwrap();
        let lying = lame_stream_claiming(true, 5, 7, 576, 300);
        assert_eq!(sound(&lying).check_stream().unwrap().issues, [Issue::XingFrames { tag: 7, stream: 5 }]);
        let mut bad = lame_stream(true, 5, 576, 300);
        bad[50] ^= 1;
        assert_eq!(sound(&bad).check_stream().unwrap().issues, [Issue::LameCrc]);
    }

    #[test]
    fn pcm_length_follows_channels_and_count() {
        assert!(Sound::parse(&pcm16_file(2, 7)).unwrap().check_stream().unwrap().issues.is_empty());
        assert_eq!(pcm_samples(Format::Pcm8, 2, 10).unwrap(), 5);
        assert!(pcm_samples(Format::Pcm16, 2, 10).is_err());
        assert!(pcm_samples(Format::Pcm16, 0, 0).is_err());
        let stream = vec![0u8; 9];
        let s = Sound::parse(&file(&ctrl("PCM16", 44100, 1, 4, 5, 0, 9), &stream)).unwrap();
        let issues = s.check_stream().unwrap().issues;
        assert!(matches!(issues[..], [Issue::BadStream(_), Issue::LoopStart { start: 5, count: 4 }]), "{issues:?}");
    }

    #[test]
    fn adpcm_and_a_short_stream_are_flagged() {
        let s = Sound::parse(&file(&ctrl("ADPCM", 44100, 1, 4, -1, 0, 9), &[0; 4])).unwrap();
        assert_eq!(s.check_stream().unwrap().issues, [Issue::StreamingSize { header: 9, stream: 4 }, Issue::Unplayable(Format::Adpcm)]);
    }
}
