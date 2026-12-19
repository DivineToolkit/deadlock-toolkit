//! liblz4 block API: HC level 12 buffers and the saver's chained blob chunks.

use std::ffi::{c_char, c_int, c_void};

use crate::budget;
use crate::error::{Error, Result};

// HC streaming and dictionary decoding are compiled into lz4-sys but not declared there.
extern "C" {
    fn LZ4_createStreamHC() -> *mut c_void;
    fn LZ4_freeStreamHC(stream: *mut c_void) -> c_int;
    fn LZ4_resetStreamHC_fast(stream: *mut c_void, level: c_int);
    fn LZ4_compress_HC_continue(stream: *mut c_void, src: *const c_char, dst: *mut c_char, src_size: c_int, dst_capacity: c_int) -> c_int;
    fn LZ4_decompress_safe_usingDict(
        src: *const c_char,
        dst: *mut c_char,
        src_size: c_int,
        dst_capacity: c_int,
        dict: *const c_char,
        dict_size: c_int,
    ) -> c_int;
}

const LEVEL: c_int = 12;
const WINDOW: usize = 0x10000;

fn int(n: usize, what: &'static str) -> Result<c_int> {
    c_int::try_from(n).map_err(|_| Error::FieldOverflow { what, value: n as u64 })
}

pub(crate) fn bound(n: usize) -> usize {
    n.saturating_add(n / 255).saturating_add(16)
}

/// The liblz4 version linked in; a change can change compressed bytes.
pub fn liblz4_version() -> u32 {
    // SAFETY: no arguments, returns a constant.
    unsafe { lz4_sys::LZ4_versionNumber() as u32 }
}

/// One buffer at HC level 12, as the saver writes each buffer with a fresh stream.
pub(crate) fn compress(src: &[u8]) -> Result<Vec<u8>> {
    let cap = bound(src.len());
    let mut dst = vec![0u8; cap];
    // SAFETY: both slices are valid for the lengths passed.
    let n = unsafe { lz4_sys::LZ4_compress_HC(src.as_ptr().cast(), dst.as_mut_ptr().cast(), int(src.len(), "lz4 input")?, int(cap, "lz4 output")?, LEVEL) };
    if n <= 0 {
        return Err(Error::Compress { what: "lz4 buffer" });
    }
    dst.truncate(n as usize);
    Ok(dst)
}

/// Decompresses `src` into exactly `size` bytes.
pub(crate) fn decompress(src: &[u8], size: usize, what: &'static str) -> Result<Vec<u8>> {
    let mut dst = budget::zeroed(size, what)?;
    // SAFETY: both slices are valid for the lengths passed; liblz4 never writes past `size`.
    let n = unsafe { lz4_sys::LZ4_decompress_safe(src.as_ptr().cast(), dst.as_mut_ptr().cast(), int(src.len(), what)?, int(size, what)?) };
    if n < 0 {
        return Err(Error::Decompress { what });
    }
    if n as usize != size {
        return Err(Error::DecompressedSize { what, got: n as u64, want: size as u64 });
    }
    Ok(dst)
}

/// Decompresses one blob chunk to the end of `out`, with the last 64 KiB of `out` as history.
pub(crate) fn decompress_chunk(src: &[u8], out: &mut Vec<u8>, max: usize) -> Result<usize> {
    let start = out.len();
    out.try_reserve_exact(max).map_err(|_| Error::Alloc { what: "blob chunk", bytes: max as u64 })?;
    out.resize(start + max, 0);
    let dict = start.min(WINDOW);
    let base = out.as_mut_ptr();
    // SAFETY: the dictionary is `out[start - dict..start]`, the destination `out[start..start + max]`, both in one allocation.
    let n = unsafe {
        LZ4_decompress_safe_usingDict(
            src.as_ptr().cast(),
            base.add(start).cast(),
            int(src.len(), "blob chunk")?,
            int(max, "blob chunk")?,
            base.add(start - dict).cast(),
            int(dict, "blob history")?,
        )
    };
    if n <= 0 {
        out.truncate(start);
        return Err(Error::Decompress { what: "blob chunk" });
    }
    out.truncate(start + n as usize);
    Ok(n as usize)
}

/// The saver's blob stream: one HC stream, chunks copied into a ring that wraps at 64 KiB.
pub(crate) struct ChunkWriter {
    stream: *mut c_void,
    ring: Vec<u8>,
    pos: usize,
    frame: usize,
}

impl ChunkWriter {
    pub(crate) fn new(frame: usize) -> Result<Self> {
        if frame == 0 {
            return Err(Error::FieldOverflow { what: "lz4 frame size", value: 0 });
        }
        // SAFETY: plain allocation, checked for null below.
        let stream = unsafe { LZ4_createStreamHC() };
        if stream.is_null() {
            return Err(Error::Compress { what: "lz4 stream" });
        }
        // SAFETY: `stream` was just created.
        unsafe { LZ4_resetStreamHC_fast(stream, LEVEL) };
        Ok(ChunkWriter { stream, ring: vec![0u8; WINDOW + frame], pos: 0, frame })
    }

    /// Compresses one blob; pushes each chunk's compressed size to `sizes` and its bytes to `data`.
    pub(crate) fn blob(&mut self, blob: &[u8], sizes: &mut Vec<u8>, data: &mut Vec<u8>) -> Result<()> {
        let mut out = vec![0u8; bound(self.frame)];
        for chunk in blob.chunks(self.frame) {
            self.ring[self.pos..self.pos + chunk.len()].copy_from_slice(chunk);
            // SAFETY: the source lies inside `ring`, which outlives the stream's use of it; `out` holds `bound(frame)` bytes.
            let n = unsafe {
                LZ4_compress_HC_continue(
                    self.stream,
                    self.ring.as_ptr().add(self.pos).cast(),
                    out.as_mut_ptr().cast(),
                    int(chunk.len(), "blob chunk")?,
                    int(out.len(), "blob chunk")?,
                )
            };
            let n = u16::try_from(n).ok().filter(|&n| n > 0).ok_or(Error::Compress { what: "blob chunk" })?;
            sizes.extend_from_slice(&n.to_le_bytes());
            data.extend_from_slice(&out[..usize::from(n)]);
            self.pos += chunk.len();
            if self.pos >= WINDOW {
                self.pos = 0;
            }
        }
        Ok(())
    }
}

impl Drop for ChunkWriter {
    fn drop(&mut self) {
        // SAFETY: created in `new`, freed once.
        unsafe { LZ4_freeStreamHC(self.stream) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liblz4_is_the_version_the_corpus_gate_measured() {
        assert_eq!(liblz4_version(), 11000, "a new liblz4 can change compressed bytes: rerun the corpus gate");
    }

    #[test]
    fn buffer_round_trip() {
        let src: Vec<u8> = (0..5000u32).map(|i| (i % 7) as u8).collect();
        let c = compress(&src).unwrap();
        assert!(c.len() < src.len());
        assert_eq!(decompress(&c, src.len(), "t").unwrap(), src);
        assert!(matches!(decompress(&c, src.len() + 1, "t"), Err(Error::DecompressedSize { .. })));
    }

    #[test]
    fn chunks_decode_with_history() {
        let a: Vec<u8> = (0..40000u32).map(|i| (i * 31 % 251) as u8).collect();
        let b = a.clone();
        let mut w = ChunkWriter::new(16384).unwrap();
        let (mut sizes, mut data) = (Vec::new(), Vec::new());
        w.blob(&a, &mut sizes, &mut data).unwrap();
        w.blob(&b, &mut sizes, &mut data).unwrap();
        assert_eq!(sizes.len(), 12);
        let mut out = Vec::new();
        let mut at = 0;
        for s in sizes.chunks(2) {
            let n = usize::from(u16::from_le_bytes([s[0], s[1]]));
            decompress_chunk(&data[at..at + n], &mut out, 16384).unwrap();
            at += n;
        }
        assert_eq!(out, [a, b].concat());
    }
}
