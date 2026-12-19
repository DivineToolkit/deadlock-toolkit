//! ZSTD with the saver's settings: level 7, checksum, worker threads above 1 MiB.

use zstd_safe::zstd_sys::ZSTD_EndDirective;
use zstd_safe::{CCtx, CParameter, DCtx, DParameter, InBuffer, OutBuffer};

use crate::budget;
use crate::error::{Error, Result};

const LEVEL: i32 = 7;
const MT_ABOVE: usize = 0x10_0000;
const OUT_CHUNK: usize = 0x1_0000;
// RLE blocks reach 32768:1; a larger declared size cannot come from this input.
const MAX_RATIO: u64 = 32768;
// Game frames use windows up to 2^21; the streaming decoder allocates one window.
const WINDOW_LOG_MAX: u32 = 23;

/// The libzstd version linked in; a change can change compressed bytes.
pub fn libzstd_version() -> u32 {
    zstd_safe::version_number()
}

/// Rejects declared sizes this many compressed bytes cannot produce.
pub(crate) fn check_size(compressed: usize, size: usize, what: &'static str) -> Result<()> {
    let limit = (compressed as u64).saturating_mul(MAX_RATIO).saturating_add(0x2_0000);
    if size as u64 > limit {
        return Err(Error::TooLarge { what, value: size as u64, limit });
    }
    Ok(())
}

/// Length of the frame at the start of `src`.
pub(crate) fn frame_len(src: &[u8], what: &'static str) -> Result<usize> {
    zstd_safe::find_frame_compressed_size(src).map_err(|_| Error::Decompress { what })
}

/// Decompresses one frame into exactly `size` bytes.
pub(crate) fn decompress(frame: &[u8], size: usize, what: &'static str) -> Result<Vec<u8>> {
    check_size(frame.len(), size, what)?;
    match zstd_safe::get_frame_content_size(frame) {
        // Buffer frames record their size: it must match before anything is allocated.
        Ok(Some(n)) if n != size as u64 => Err(Error::DecompressedSize { what, got: n, want: size as u64 }),
        Ok(Some(_)) => {
            let mut out = budget::vec_for(size, what)?;
            let n = dctx(what)?.decompress(&mut out, frame).map_err(|_| Error::Decompress { what })?;
            if n != size {
                return Err(Error::DecompressedSize { what, got: n as u64, want: size as u64 });
            }
            Ok(out)
        }
        // The blob frame is streamed without a size: grow as output arrives, never past `size`.
        Ok(None) => streamed(frame, size, what),
        Err(_) => Err(Error::Decompress { what }),
    }
}

fn dctx(what: &'static str) -> Result<DCtx<'static>> {
    let mut cx = DCtx::create();
    cx.set_parameter(DParameter::WindowLogMax(WINDOW_LOG_MAX)).map_err(|_| Error::Decompress { what })?;
    Ok(cx)
}

fn streamed(frame: &[u8], size: usize, what: &'static str) -> Result<Vec<u8>> {
    let mut cx = dctx(what)?;
    let mut input = InBuffer::around(frame);
    let mut out = Vec::new();
    loop {
        if out.len() == size {
            // Full: the frame must end here without producing another byte.
            let mut probe = [0u8; 1];
            let mut o = OutBuffer::around(&mut probe[..]);
            let left = cx.decompress_stream(&mut o, &mut input).map_err(|_| Error::Decompress { what })?;
            if o.pos() > 0 {
                return Err(Error::DecompressedSize { what, got: size as u64 + 1, want: size as u64 });
            }
            if left != 0 {
                return Err(Error::Decompress { what });
            }
            return Ok(out);
        }
        let more = OUT_CHUNK.min(size - out.len());
        budget::grow(&mut out, more, size, what)?;
        let (in_before, len_before) = (input.pos(), out.len());
        let left = {
            let pos = out.len();
            let mut o = OutBuffer::around_pos(&mut out, pos);
            cx.decompress_stream(&mut o, &mut input).map_err(|_| Error::Decompress { what })?
        };
        if out.len() > size {
            return Err(Error::DecompressedSize { what, got: out.len() as u64, want: size as u64 });
        }
        if left == 0 {
            if out.len() != size {
                return Err(Error::DecompressedSize { what, got: out.len() as u64, want: size as u64 });
            }
            return Ok(out);
        }
        if input.pos() == in_before && out.len() == len_before {
            return Err(Error::Decompress { what });
        }
    }
}

/// One context for the whole block, as the saver uses.
pub(crate) struct Encoder {
    cx: CCtx<'static>,
}

impl Encoder {
    /// `total` is buffers plus blobs: above 1 MiB the saver turns on worker threads.
    pub(crate) fn new(total: usize) -> Result<Self> {
        let mut cx = CCtx::create();
        let fail = |_| Error::Compress { what: "zstd parameters" };
        cx.set_parameter(CParameter::CompressionLevel(LEVEL)).map_err(fail)?;
        cx.set_parameter(CParameter::ChecksumFlag(true)).map_err(fail)?;
        if total > MT_ABOVE {
            cx.set_parameter(CParameter::NbWorkers(1)).map_err(fail)?;
        }
        Ok(Encoder { cx })
    }

    /// A buffer: ended in one call, so the frame records its size.
    pub(crate) fn buffer(&mut self, src: &[u8]) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.drain(&mut out, &mut InBuffer::around(src))?;
        Ok(out)
    }

    /// The blobs: streamed one by one, then ended, so the frame has no size.
    pub(crate) fn blobs(&mut self, blobs: &[&[u8]]) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut chunk = vec![0u8; OUT_CHUNK];
        for blob in blobs {
            let mut input = InBuffer::around(blob);
            while input.pos() < blob.len() {
                let mut o = OutBuffer::around(&mut chunk[..]);
                self.cx.compress_stream2(&mut o, &mut input, ZSTD_EndDirective::ZSTD_e_continue).map_err(|_| Error::Compress { what: "zstd blobs" })?;
                let n = o.pos();
                out.extend_from_slice(&chunk[..n]);
            }
        }
        self.drain(&mut out, &mut InBuffer::around(&[]))?;
        Ok(out)
    }

    /// Ends the frame through a 64 KiB output window, as the saver does.
    fn drain(&mut self, out: &mut Vec<u8>, input: &mut InBuffer<'_>) -> Result<()> {
        let mut chunk = vec![0u8; OUT_CHUNK];
        loop {
            let mut o = OutBuffer::around(&mut chunk[..]);
            let left = self.cx.compress_stream2(&mut o, input, ZSTD_EndDirective::ZSTD_e_end).map_err(|_| Error::Compress { what: "zstd frame" })?;
            let n = o.pos();
            out.extend_from_slice(&chunk[..n]);
            if left == 0 {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libzstd_is_the_version_the_corpus_gate_measured() {
        assert_eq!(libzstd_version(), 10600, "a new libzstd can change compressed bytes: rerun the corpus gate");
    }

    #[test]
    fn frames_round_trip() {
        let a: Vec<u8> = (0..3000u32).map(|i| (i % 13) as u8).collect();
        let mut e = Encoder::new(a.len()).unwrap();
        let one = e.buffer(&a).unwrap();
        let two = e.blobs(&[&a[..1000], &a[1000..]]).unwrap();
        assert_eq!(frame_len(&one, "t").unwrap(), one.len());
        assert_eq!(decompress(&one, a.len(), "t").unwrap(), a);
        assert_eq!(decompress(&two, a.len(), "t").unwrap(), a);
        // Checksum on both; only the buffer frame records its size.
        assert_eq!((one[4], two[4]), (0x64, 0x04));
    }

    #[test]
    fn a_frame_must_produce_exactly_the_declared_size() {
        let a: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let mut e = Encoder::new(a.len()).unwrap();
        let sized = e.buffer(&a).unwrap();
        let streamed = e.blobs(&[&a[..]]).unwrap();
        let n = a.len();
        assert!(matches!(decompress(&sized, n - 1, "t"), Err(Error::DecompressedSize { got, .. }) if got == n as u64));
        assert!(matches!(decompress(&sized, n + 1, "t"), Err(Error::DecompressedSize { got, .. }) if got == n as u64));
        assert!(matches!(decompress(&streamed, n - 1, "t"), Err(Error::DecompressedSize { got, .. }) if got == n as u64));
        assert!(matches!(decompress(&streamed, n + 1, "t"), Err(Error::DecompressedSize { got, .. }) if got == n as u64));
        assert!(matches!(decompress(&streamed[..streamed.len() - 1], n, "t"), Err(Error::Decompress { .. })));
        assert_eq!(decompress(&streamed, n, "t").unwrap(), a);
    }

    #[test]
    fn a_frame_with_a_huge_window_is_refused() {
        let a = vec![5u8; 1000];
        let mut cx = CCtx::create();
        cx.set_parameter(CParameter::WindowLog(27)).unwrap();
        let mut out = vec![0u8; 4096];
        let mut o = OutBuffer::around(&mut out[..]);
        cx.compress_stream2(&mut o, &mut InBuffer::around(&a), ZSTD_EndDirective::ZSTD_e_continue).unwrap();
        while cx.compress_stream2(&mut o, &mut InBuffer::around(&[]), ZSTD_EndDirective::ZSTD_e_end).unwrap() != 0 {}
        let n = o.pos();
        assert_eq!(out[4] & 0x20, 0, "the frame carries a window descriptor");
        assert!(matches!(decompress(&out[..n], a.len(), "t"), Err(Error::Decompress { .. })));
    }

    #[test]
    fn declared_size_is_bounded_by_the_input() {
        assert!(matches!(decompress(&[0x28, 0xb5, 0x2f, 0xfd], 1 << 30, "t"), Err(Error::TooLarge { .. })));
    }
}
