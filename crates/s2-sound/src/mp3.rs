//! MPEG audio Layer III frame walk with the Xing/Info and LAME tags, as far as the header fields need.

use crate::{Error, Result};

/// MPEG version of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MpegVersion {
    Mpeg1,
    Mpeg2,
    Mpeg25,
}

/// One frame header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub version: MpegVersion,
    /// Kilobits per second.
    pub bitrate: u32,
    pub rate: u32,
    pub channels: u32,
    pub padding: bool,
    pub crc: bool,
    /// Bytes, header included.
    pub len: usize,
    /// Samples per channel: 1152 for MPEG-1, 576 otherwise.
    pub samples: u32,
}

const L3_V1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
const L3_V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

impl FrameHeader {
    /// A Layer III header at the start of `b`; free-format and reserved values are not frames.
    pub fn parse(b: &[u8]) -> Option<FrameHeader> {
        let h = u32::from_be_bytes(b.get(..4)?.try_into().ok()?);
        if h >> 21 != 0x7ff || (h >> 17) & 3 != 1 {
            return None;
        }
        let version = match (h >> 19) & 3 {
            3 => MpegVersion::Mpeg1,
            2 => MpegVersion::Mpeg2,
            0 => MpegVersion::Mpeg25,
            _ => return None,
        };
        let (br, sr) = (((h >> 12) & 15) as usize, ((h >> 10) & 3) as usize);
        if br == 0 || br == 15 || sr == 3 {
            return None;
        }
        let (rate, bitrate, coef, samples) = match version {
            MpegVersion::Mpeg1 => ([44100, 48000, 32000][sr], L3_V1[br], 144, 1152),
            MpegVersion::Mpeg2 => ([22050, 24000, 16000][sr], L3_V2[br], 72, 576),
            MpegVersion::Mpeg25 => ([11025, 12000, 8000][sr], L3_V2[br], 72, 576),
        };
        let padding = (h >> 9) & 1 == 1;
        let len = (coef * bitrate * 1000 / rate + u32::from(padding)) as usize;
        Some(FrameHeader { version, bitrate, rate, channels: if (h >> 6) & 3 == 3 { 1 } else { 2 }, padding, crc: (h >> 16) & 1 == 0, len, samples })
    }

    // Where the side information ends: the Xing tag starts here.
    fn side_info_end(&self) -> usize {
        let side = match (self.version, self.channels) {
            (MpegVersion::Mpeg1, 1) => 17,
            (MpegVersion::Mpeg1, _) => 32,
            (_, 1) => 9,
            _ => 17,
        };
        4 + if self.crc { 2 } else { 0 } + side
    }
}

/// The LAME extension of a Xing/Info tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LameTag {
    /// The 9-byte encoder text (`LAME3.100`, `Lavc58.54`...).
    pub encoder: [u8; 9],
    /// Encoder delay in samples.
    pub delay: u16,
    /// Padding at the end in samples.
    pub padding: u16,
    /// Whether the tag CRC over the frame up to the CRC field holds.
    pub crc_ok: bool,
}

/// The Xing (VBR) or Info (CBR) tag frame that starts a LAME stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XingTag {
    /// `true` for `Xing`, `false` for `Info`.
    pub vbr: bool,
    /// Audio frames, the tag frame not counted.
    pub frames: Option<u32>,
    /// Stream bytes, the tag frame counted.
    pub bytes: Option<u32>,
    pub lame: Option<LameTag>,
}

/// What a walk over every frame found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mp3Layout {
    /// The first frame's header.
    pub first: FrameHeader,
    /// Frames, the tag frame counted.
    pub frames: u32,
    /// The tag in the first frame, if any.
    pub tag: Option<XingTag>,
    /// Whether every frame has the first frame's version, rate and channel count.
    pub uniform: bool,
    /// Bytes after the last whole frame.
    pub trailing: usize,
}

impl Mp3Layout {
    /// Frames that carry audio: the tag frame is not decoded.
    pub fn audio_frames(&self) -> u32 {
        self.frames - u32::from(self.tag.is_some())
    }

    /// Whether the LAME tag's CRC fails.
    pub fn lame_crc_bad(&self) -> bool {
        self.tag.as_ref().and_then(|t| t.lame.as_ref()).is_some_and(|x| !x.crc_ok)
    }

    /// `(tag, walked)` when the tag's frame count is not the audio frames found.
    pub fn xing_frames_mismatch(&self) -> Option<(u32, u32)> {
        let n = self.tag.as_ref()?.frames?;
        (n != self.audio_frames()).then_some((n, self.audio_frames()))
    }

    /// The decoded length per channel with the LAME delay and padding removed, as a gapless decoder plays it;
    /// without a LAME tag nothing is trimmed.
    pub fn gapless_samples(&self) -> u64 {
        let all = u64::from(self.audio_frames()) * u64::from(self.first.samples);
        match self.tag.as_ref().and_then(|t| t.lame.as_ref()) {
            Some(l) => all.saturating_sub(u64::from(l.delay) + u64::from(l.padding)),
            None => all,
        }
    }
}

// CRC-16 with polynomial 0x8005, reflected, as the LAME tag stores it.
fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= u16::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xa001 } else { crc >> 1 };
        }
    }
    crc
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The Xing/Info tag of a frame, `None` when the frame is audio.
pub fn xing_tag(frame: &[u8], header: &FrameHeader) -> Option<XingTag> {
    let at = header.side_info_end();
    let vbr = match frame.get(at..at + 4)? {
        b"Xing" => true,
        b"Info" => false,
        _ => return None,
    };
    let flags = be32(frame, at + 4)?;
    let mut p = at + 8;
    let mut field = |bit: u32, len: usize| {
        let present = flags & bit != 0;
        let v = if present { be32(frame, p) } else { None };
        if present {
            p += len;
        }
        v
    };
    let frames = field(1, 4);
    let bytes = field(2, 4);
    let _toc = field(4, 100);
    let _quality = field(8, 4);
    let lame = frame.get(p..p + 36).and_then(|l| {
        let encoder: [u8; 9] = l[..9].try_into().ok()?;
        if !encoder.iter().all(|c| c.is_ascii_graphic() || *c == b' ' || *c == 0) || encoder[0] == 0 {
            return None;
        }
        let d = &l[21..24];
        let delay = (u16::from(d[0]) << 4) | (u16::from(d[1]) >> 4);
        let padding = (u16::from(d[1] & 15) << 8) | u16::from(d[2]);
        let stored = u16::from_be_bytes([l[34], l[35]]);
        let crc_ok = frame.get(..p + 34).is_some_and(|f| crc16(f) == stored);
        Some(LameTag { encoder, delay, padding, crc_ok })
    });
    Some(XingTag { vbr, frames, bytes, lame })
}

/// Walks every frame from the start of `stream`; it must start on a Layer III frame.
pub fn scan(stream: &[u8]) -> Result<Mp3Layout> {
    let first = FrameHeader::parse(stream).ok_or_else(|| Error::Mp3("the stream does not start with a Layer III frame".into()))?;
    let mut at = 0usize;
    let mut frames = 0u32;
    let mut uniform = true;
    let mut tag = None;
    while let Some(h) = stream.get(at..).and_then(FrameHeader::parse) {
        let Some(frame) = stream.get(at..at + h.len) else { break };
        if frames == 0 {
            tag = xing_tag(frame, &h);
        }
        uniform &= (h.version, h.rate, h.channels) == (first.version, first.rate, first.channels);
        frames = frames.checked_add(1).ok_or_else(|| Error::Mp3("too many frames".into()))?;
        at += h.len;
    }
    Ok(Mp3Layout { first, frames, tag, uniform, trailing: stream.len() - at })
}

/// `bytes` without an ID3v2 tag at the start and an ID3v1 tag at the end, which the compiler does not keep.
pub fn trim_tags(bytes: &[u8]) -> &[u8] {
    let mut b = bytes;
    if let Some(h) = b.get(..10).filter(|h| h.starts_with(b"ID3")) {
        let size = h[6..10].iter().fold(0usize, |s, &x| (s << 7) | usize::from(x & 0x7f));
        let footer = if h[5] & 0x10 != 0 { 10 } else { 0 };
        b = b.get(10 + size + footer..).unwrap_or_default();
    }
    if b.len() >= 128 && b[b.len() - 128..].starts_with(b"TAG") {
        b = &b[..b.len() - 128];
    }
    b
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A silent MPEG-1 Layer III frame at 128 kbps, 44.1 kHz.
    pub(crate) fn frame(mono: bool, pad: bool) -> Vec<u8> {
        let h: u32 = 0xfffb_9000 | (u32::from(pad) << 9) | if mono { 3 << 6 } else { 0 };
        let len = 144 * 128_000 / 44100 + usize::from(pad);
        let mut f = vec![0u8; len];
        f[..4].copy_from_slice(&h.to_be_bytes());
        f
    }

    /// An Info tag frame with a LAME extension.
    pub(crate) fn info_frame(mono: bool, audio_frames: u32, delay: u16, padding: u16) -> Vec<u8> {
        let mut f = frame(mono, false);
        let at = if mono { 21 } else { 36 };
        f[at..at + 4].copy_from_slice(b"Info");
        f[at + 4..at + 8].copy_from_slice(&3u32.to_be_bytes());
        f[at + 8..at + 12].copy_from_slice(&audio_frames.to_be_bytes());
        let l = at + 16;
        f[l..l + 9].copy_from_slice(b"LAME3.100");
        f[l + 21] = (delay >> 4) as u8;
        f[l + 22] = (((delay & 15) << 4) | (padding >> 8)) as u8;
        f[l + 23] = padding as u8;
        let crc = crc16(&f[..l + 34]);
        f[l + 34..l + 36].copy_from_slice(&crc.to_be_bytes());
        f
    }

    pub(crate) fn lame_stream(mono: bool, audio_frames: u32, delay: u16, padding: u16) -> Vec<u8> {
        lame_stream_claiming(mono, audio_frames, audio_frames, delay, padding)
    }

    /// As [`lame_stream`], with a tag that counts `claimed` frames (and a CRC that holds).
    pub(crate) fn lame_stream_claiming(mono: bool, audio_frames: u32, claimed: u32, delay: u16, padding: u16) -> Vec<u8> {
        let mut s = info_frame(mono, claimed, delay, padding);
        for i in 0..audio_frames {
            s.extend(frame(mono, i % 3 == 1));
        }
        s
    }

    #[test]
    fn reads_frame_headers() {
        let h = FrameHeader::parse(&frame(true, true)).unwrap();
        assert_eq!((h.version, h.bitrate, h.rate, h.channels, h.len, h.samples, h.crc), (MpegVersion::Mpeg1, 128, 44100, 1, 418, 1152, false));
        // MPEG-2, 22.05 kHz, 32 kbps, mono.
        let h = FrameHeader::parse(&[0xff, 0xf3, 0x40, 0xc0]).unwrap();
        assert_eq!((h.version, h.rate, h.bitrate, h.len, h.samples), (MpegVersion::Mpeg2, 22050, 32, 104, 576));
        for bad in [[0xff, 0xfb, 0xf0, 0], [0xff, 0xfb, 0x0c, 0], [0xff, 0xfd, 0x90, 0], [0xff, 0xeb, 0x90, 0], [0, 0, 0, 0]] {
            assert_eq!(FrameHeader::parse(&bad), None, "{bad:02x?}");
        }
    }

    #[test]
    fn walks_frames_and_reads_the_lame_tag() {
        let s = lame_stream(false, 10, 576, 1000);
        let l = scan(&s).unwrap();
        assert_eq!((l.frames, l.audio_frames(), l.uniform, l.trailing), (11, 10, true, 0));
        let tag = l.tag.as_ref().unwrap();
        assert_eq!((tag.vbr, tag.frames, tag.bytes), (false, Some(10), Some(0)));
        let lame = tag.lame.as_ref().unwrap();
        assert_eq!((&lame.encoder, lame.delay, lame.padding, lame.crc_ok), (b"LAME3.100", 576, 1000, true));
        assert_eq!(l.gapless_samples(), 10 * 1152 - 576 - 1000);
    }

    #[test]
    fn without_a_tag_every_frame_counts() {
        let s: Vec<u8> = (0..4).flat_map(|_| frame(true, false)).collect();
        let l = scan(&s).unwrap();
        assert_eq!((l.frames, l.tag.is_none(), l.gapless_samples()), (4, true, 4 * 1152));
    }

    #[test]
    fn mixed_frames_and_junk_are_reported() {
        let mut s = lame_stream(true, 2, 576, 0);
        s.extend(frame(false, false));
        s.extend([1, 2, 3]);
        let l = scan(&s).unwrap();
        assert_eq!((l.frames, l.uniform, l.trailing), (4, false, 3));
        assert!(scan(b"RIFF....").is_err());
    }

    #[test]
    fn a_damaged_tag_fails_its_crc() {
        let mut s = lame_stream(true, 2, 576, 0);
        s[50] ^= 1;
        assert!(!scan(&s).unwrap().tag.unwrap().lame.unwrap().crc_ok);
    }

    #[test]
    fn tag_damage_is_told_apart() {
        let l = scan(&lame_stream(true, 3, 576, 0)).unwrap();
        assert_eq!((l.lame_crc_bad(), l.xing_frames_mismatch()), (false, None));
        let l = scan(&lame_stream_claiming(true, 3, 5, 576, 0)).unwrap();
        assert_eq!((l.lame_crc_bad(), l.xing_frames_mismatch()), (false, Some((5, 3))));
        let mut s = lame_stream(true, 3, 576, 0);
        s[50] ^= 1;
        assert!(scan(&s).unwrap().lame_crc_bad());
    }

    #[test]
    fn trims_id3_tags() {
        let audio = lame_stream(true, 2, 576, 0);
        let mut b = b"ID3\x04\x00\x00\x00\x00\x00\x05hello".to_vec();
        b.extend(&audio);
        b.extend(b"TAG");
        b.extend([0u8; 125]);
        assert_eq!(trim_tags(&b), &audio[..]);
        assert_eq!(trim_tags(&audio), &audio[..]);
        assert_eq!(trim_tags(b"ID3\x04\x00\x00\x7f\x7f\x7f\x7f"), b"");
    }

    #[test]
    fn never_panics_on_damaged_streams() {
        let s = lame_stream(false, 3, 576, 100);
        for n in 0..s.len() {
            let _ = scan(&s[..n]).map(|l| l.gapless_samples());
            let _ = trim_tags(&s[..n]);
        }
        for at in 0..60 {
            let mut g = s.clone();
            g[at] = 0xff;
            let _ = scan(&g).map(|l| l.gapless_samples());
        }
    }
}
