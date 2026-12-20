//! Vertex, index and tools buffers: decoded as `meshsystem.dll` decodes them (`sub_180046110` for the buffer
//! lists, `sub_180046A70` for the old layout), and written back so the engine decodes them to the given bytes.
//!
//! The engine decodes a buffer only when its stored bytes are fewer than `count * size`: ZSTD first when
//! flagged, then meshopt when flagged (the vertex codec for a buffer with layout fields, else the index codec),
//! else a plain copy. A buffer stored at full size is used as it is, whatever its flags say.

use std::borrow::Cow;

use crate::error::{CodecError, Error, Result};
use crate::layout::VertexLayout;
use crate::meshopt;
use crate::model::{BufferAt, BufferList, Model};
use crate::vbib::Vbib;

/// How a buffer is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Codec {
    pub meshopt: bool,
    pub zstd: bool,
    /// Meshopt runs the vertex codec (the buffer has layout fields), else the index codec.
    pub vertex: bool,
    /// Index-sequence or meshlet coding, which no game file uses and the crate does not decode.
    pub other: bool,
}

/// One buffer of a mesh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BufferInfo {
    pub at: BufferAt,
    /// The block holding it (the `MBUF` or `TBUF` block for the old layout).
    pub block: usize,
    pub count: u32,
    pub stride: u32,
    pub codec: Codec,
    pub layout: Option<VertexLayout>,
    /// Stored bytes.
    pub stored: usize,
}

fn total(count: u32, stride: u32, limit: u64) -> std::result::Result<usize, CodecError> {
    let t = u64::from(count) * u64::from(stride);
    if t > limit {
        return Err(CodecError::TooLarge(t));
    }
    usize::try_from(t).map_err(|_| CodecError::TooLarge(t))
}

/// Decodes stored bytes into exactly `count * stride` bytes, as the engine does; `limit` bounds the result.
pub fn decode_stored(stored: &[u8], count: u32, stride: u32, codec: Codec, limit: u64) -> std::result::Result<Vec<u8>, CodecError> {
    let want = total(count, stride, limit)?;
    if stored.len() >= want {
        return Ok(stored[..want].to_vec());
    }
    let unzipped;
    let mut data = stored;
    if codec.zstd {
        let mut out: Vec<u8> = Vec::new();
        out.try_reserve_exact(want).map_err(|_| CodecError::TooLarge(want as u64))?;
        zstd_safe::decompress(&mut out, stored).map_err(|_| CodecError::Zstd)?;
        unzipped = out;
        data = &unzipped;
    }
    let codec_err = |e: Error| match e {
        Error::Codec(c) => c,
        other => CodecError::Stream(if matches!(other, Error::TooLarge { .. }) { "too large" } else { "does not decode" }),
    };
    let out = if codec.meshopt {
        if codec.other {
            return Err(CodecError::Stream("index-sequence and meshlet coding are not decoded"));
        }
        if codec.vertex {
            meshopt::decode_vertices(data, count as usize, stride as usize).map_err(codec_err)?
        } else {
            meshopt::decode_indices(data, count as usize, stride as usize).map_err(codec_err)?
        }
    } else {
        data.to_vec()
    };
    if out.len() != want {
        return Err(CodecError::Size { got: out.len() as u64, want: want as u64 });
    }
    Ok(out)
}

/// Stores `raw` under the buffer's flags so the engine decodes it back to `raw`. When coding does not make it
/// smaller, the raw bytes are stored, which the engine then uses as they are.
pub fn encode_stored(raw: &[u8], stride: u32, codec: Codec) -> std::result::Result<Vec<u8>, CodecError> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    if stride == 0 || !raw.len().is_multiple_of(stride as usize) {
        return Err(CodecError::Length { got: raw.len(), stride: stride as usize });
    }
    let mut s: Cow<'_, [u8]> = Cow::Borrowed(raw);
    if codec.meshopt && !codec.other && !raw.is_empty() {
        let coded = if codec.vertex { meshopt::encode_vertices(raw, stride as usize) } else { meshopt::encode_indices(raw, stride as usize) };
        match coded {
            // ZSTD must unpack within `count * size`, so a meshopt stream must be smaller than the raw bytes.
            Ok(c) if c.len() < raw.len() => s = Cow::Owned(c),
            _ => return Ok(raw.to_vec()),
        }
    }
    if codec.zstd && !raw.is_empty() {
        let mut out = Vec::with_capacity(zstd_safe::compress_bound(s.len()));
        zstd_safe::compress(&mut out, &s, zstd_safe::max_c_level()).map_err(|_| CodecError::Zstd)?;
        s = Cow::Owned(out);
    }
    if s.len() >= raw.len() {
        return Ok(raw.to_vec());
    }
    Ok(s.into_owned())
}

impl Model<'_> {
    fn vbib(&self, index: usize) -> Result<Vbib> {
        let b = self.block(index).ok_or(Error::Vbib { index, reason: "null block" })?;
        Vbib::parse(b).map_err(|reason| Error::Vbib { index, reason })
    }

    /// Every buffer of every mesh, in `CTRL` order (buffer lists, then the old layout's vertex, index and tools buffers).
    pub fn buffers(&self) -> Result<Vec<BufferInfo>> {
        let mut out = Vec::new();
        for (m, slot) in self.meshes.iter().enumerate() {
            let e = &slot.entry;
            for (list, bufs) in [(BufferList::Vertex, &e.vertex_buffers), (BufferList::Index, &e.index_buffers), (BufferList::Tools, &e.tools_buffers)] {
                for (b, d) in bufs.iter().enumerate() {
                    let Some(block) = usize::try_from(d.block).ok().filter(|&i| self.block(i).is_some()) else { continue };
                    let layout = d.vertex_layout();
                    let other = d.index_sequence || d.meshlet_version.is_some_and(|v| v & 0xFF != 0xFF);
                    out.push(BufferInfo {
                        at: BufferAt::List { mesh: m, list, buffer: b },
                        block,
                        count: d.element_count,
                        stride: d.element_size,
                        codec: Codec { meshopt: d.meshopt, zstd: d.zstd, vertex: layout.is_some(), other },
                        layout,
                        stored: self.block(block).map_or(0, <[u8]>::len),
                    });
                }
            }
            for (block, tools) in [(e.vbib_block, false), (e.tools_vbib_block, true)] {
                let Ok(block) = usize::try_from(block) else { continue };
                let v = self.vbib(block)?;
                for (index, list) in [(false, &v.vertex), (true, &v.index)] {
                    for (b, x) in list.iter().enumerate() {
                        let at = match (tools, index) {
                            (false, _) => BufferAt::Vbib { mesh: m, index, buffer: b },
                            (true, false) => BufferAt::ToolsVbib { mesh: m, buffer: b },
                            (true, true) => continue,
                        };
                        let layout = x.vertex_layout();
                        out.push(BufferInfo {
                            at,
                            block,
                            count: x.count,
                            stride: x.element_size(),
                            codec: Codec { meshopt: x.meshopt(), zstd: x.zstd(), vertex: layout.is_some(), other: false },
                            layout,
                            stored: x.data.len(),
                        });
                    }
                }
            }
        }
        Ok(out)
    }

    fn buffer_info(&self, at: BufferAt) -> Result<BufferInfo> {
        self.buffers()?.into_iter().find(|b| b.at == at).ok_or(Error::NoBuffer(at))
    }

    fn stored(&self, info: &BufferInfo) -> Result<Vec<u8>> {
        match info.at {
            BufferAt::List { .. } => Ok(self.block(info.block).map(<[u8]>::to_vec).unwrap_or_default()),
            BufferAt::Vbib { index, buffer, .. } => {
                let v = self.vbib(info.block)?;
                let list = if index { v.index } else { v.vertex };
                list.into_iter().nth(buffer).map(|b| b.data).ok_or(Error::NoBuffer(info.at))
            }
            BufferAt::ToolsVbib { buffer, .. } => self.vbib(info.block)?.vertex.into_iter().nth(buffer).map(|b| b.data).ok_or(Error::NoBuffer(info.at)),
        }
    }

    /// A buffer's bytes as the engine has them after loading: exactly `count * stride`.
    pub fn decode_buffer(&self, at: BufferAt) -> Result<Vec<u8>> {
        let info = self.buffer_info(at)?;
        let stored = self.stored(&info)?;
        decode_stored(&stored, info.count, info.stride, info.codec, self.limits.buffer_limit()).map_err(|source| Error::Buffer { at, source })
    }

    /// Replaces a buffer's bytes (a whole number of elements; the count follows) under its own flags. Bytes equal
    /// to the decoded buffer change nothing, so the stored bytes stay Valve's.
    pub fn set_buffer(&mut self, at: BufferAt, data: &[u8]) -> Result<()> {
        let info = self.buffer_info(at)?;
        if info.stride == 0 && data.is_empty() && info.count == 0 {
            return Ok(());
        }
        if info.stride == 0 || !data.len().is_multiple_of(info.stride as usize) {
            return Err(Error::Buffer { at, source: CodecError::Length { got: data.len(), stride: info.stride as usize } });
        }
        let count = u32::try_from(data.len() / info.stride as usize).map_err(|_| Error::Buffer { at, source: CodecError::TooLarge(data.len() as u64) })?;
        if count == info.count && self.decode_buffer(at).is_ok_and(|d| d == data) {
            return Ok(());
        }
        if self.roles().get(info.block).is_some_and(|r| r.len() > 1) {
            return Err(Error::Layout { index: info.block, reason: "the buffer's block has another role" });
        }
        let stored = encode_stored(data, info.stride, info.codec).map_err(|source| Error::Buffer { at, source })?;
        match at {
            BufferAt::List { mesh, list, buffer } => {
                if count != info.count {
                    let key = match list {
                        BufferList::Vertex => "m_vertexBuffers",
                        BufferList::Index => "m_indexBuffers",
                        BufferList::Tools => "m_toolsBuffers",
                    };
                    let path = s2_kv3::Path::root().key("embedded_meshes").index(mesh).key(key).index(buffer).key("m_nElementCount");
                    let (b, _) = self.ctrl.as_mut().ok_or(Error::NoBuffer(at))?;
                    let index = b.index;
                    b.doc_mut().set_number(&path, s2_kv3::Number::UInt(u64::from(count))).map_err(|source| Error::Edit { index, source })?;
                }
                self.slots[info.block].bytes = Some(Cow::Owned(stored));
                self.refresh_buffers()?;
            }
            BufferAt::Vbib { .. } | BufferAt::ToolsVbib { .. } => {
                let (index, buffer) = match at {
                    BufferAt::Vbib { index, buffer, .. } => (index, buffer),
                    BufferAt::ToolsVbib { buffer, .. } => (false, buffer),
                    BufferAt::List { .. } => return Err(Error::NoBuffer(at)),
                };
                let mut v = self.vbib(info.block)?;
                let list = if index { &mut v.index } else { &mut v.vertex };
                let b = list.get_mut(buffer).ok_or(Error::NoBuffer(at))?;
                (b.count, b.data) = (count, stored);
                self.slots[info.block].bytes = Some(Cow::Owned(v.to_bytes()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERTEX: Codec = Codec { meshopt: true, zstd: false, vertex: true, other: false };

    #[test]
    fn stored_bytes_follow_the_engines_rules() {
        let raw: Vec<u8> = (0..400u32).map(|i| (i / 20) as u8).collect();
        let enc = encode_stored(&raw, 20, VERTEX).unwrap();
        assert!(enc.len() < raw.len());
        assert_eq!(decode_stored(&enc, 20, 20, VERTEX, 1 << 20).unwrap(), raw);
        // Full-size bytes are used as they are, whatever the flags.
        assert_eq!(decode_stored(&raw, 20, 20, VERTEX, 1 << 20).unwrap(), raw);
        let tools = Codec { zstd: true, ..VERTEX };
        let z = encode_stored(&raw, 20, tools).unwrap();
        assert_eq!(decode_stored(&z, 20, 20, tools, 1 << 20).unwrap(), raw);
        let zonly = Codec { meshopt: false, ..tools };
        assert_eq!(decode_stored(&encode_stored(&raw, 20, zonly).unwrap(), 20, 20, zonly, 1 << 20).unwrap(), raw);
        // Noise does not compress: stored raw.
        let mut x = 0x1234_5678u32;
        let noise: Vec<u8> = (0..64)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 24) as u8
            })
            .collect();
        assert_eq!(encode_stored(&noise, 16, tools).unwrap(), noise);
        assert!(matches!(decode_stored(&enc, 20, 20, VERTEX, 100), Err(CodecError::TooLarge(400))));
        assert!(matches!(decode_stored(&enc[..10], 20, 20, Codec { meshopt: false, ..VERTEX }, 1 << 20), Err(CodecError::Size { .. })));
        assert!(matches!(encode_stored(&raw[..7], 20, VERTEX), Err(CodecError::Length { .. })));
    }
}
