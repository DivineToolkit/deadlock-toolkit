//! Vertex, index and tools buffers: decoded as `meshsystem.dll` decodes them (`sub_180046110` for the buffer
//! lists, `sub_180046A70` for the old layout), and written back so the engine decodes them to the given bytes.
//!
//! The engine decodes a buffer only when its stored bytes are fewer than `count * size`: ZSTD first when
//! flagged, then the stream codec when flagged (the vertex stream for a buffer with layout fields, else the index stream),
//! else a plain copy. A buffer stored at full size is used as it is, whatever its flags say.

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

use crate::error::{CodecError, Error, Result};
use crate::layout::{VertexElement, VertexLayout};
use crate::model::{BufferAt, BufferList, Model};
use crate::stream;
use crate::vbib::{self, Vbib, VbibEntry};
use crate::view::DrawCall;

/// How a buffer is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Codec {
    /// The stream codec is on.
    pub coded: bool,
    pub zstd: bool,
    /// The vertex stream codec runs (the buffer has layout fields), else the index stream codec.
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
        // A frame that states its size needs no more room than that.
        let room = match zstd_safe::get_frame_content_size(stored) {
            Ok(Some(n)) => usize::try_from(n).map_or(want, |n| n.min(want)),
            Ok(None) => want,
            Err(_) => return Err(CodecError::Zstd),
        };
        let mut out: Vec<u8> = Vec::new();
        out.try_reserve_exact(room).map_err(|_| CodecError::TooLarge(want as u64))?;
        zstd_safe::decompress(&mut out, stored).map_err(|_| CodecError::Zstd)?;
        unzipped = out;
        data = &unzipped;
    }
    let codec_err = |e: Error| match e {
        Error::Codec(c) => c,
        other => CodecError::Stream(if matches!(other, Error::TooLarge { .. }) { "too large" } else { "does not decode" }),
    };
    let out = if codec.coded {
        if codec.other {
            return Err(CodecError::Stream("index-sequence and meshlet coding are not decoded"));
        }
        if codec.vertex {
            stream::decode_vertices(data, count as usize, stride as usize).map_err(codec_err)?
        } else {
            stream::decode_indices(data, count as usize, stride as usize).map_err(codec_err)?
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
    if codec.coded && !codec.other && !raw.is_empty() {
        let coded = if codec.vertex { stream::encode_vertices(raw, stride as usize) } else { stream::encode_indices(raw, stride as usize) };
        match coded {
            // ZSTD must unpack within `count * size`, so a coded stream must be smaller than the raw bytes.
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
    // Nothing is stored that the engine would decode to other bytes.
    let count = u32::try_from(raw.len() / stride as usize).map_err(|_| CodecError::TooLarge(raw.len() as u64))?;
    if decode_stored(&s, count, stride, codec, raw.len() as u64).as_deref() != Ok(raw) {
        return Err(CodecError::Stream("the coded buffer would decode to other bytes"));
    }
    Ok(s.into_owned())
}

/// Old-layout blocks scanned once per call, charged against the model's heap budget.
struct Work {
    blocks: HashMap<usize, Rc<[Vec<VbibEntry>; 2]>>,
    left: u64,
    limit: u64,
}

impl Work {
    fn charge(&mut self, bytes: usize) -> Result<()> {
        let b = bytes as u64;
        if b > self.left {
            return Err(Error::TooLarge { need: (self.limit - self.left).saturating_add(b), limit: self.limit });
        }
        self.left -= b;
        Ok(())
    }
}

// Heap one buffer description takes with `fields` layout fields.
fn info_cost(fields: usize) -> usize {
    size_of::<BufferInfo>().saturating_add(fields.saturating_mul(size_of::<VertexElement>() + 32))
}

fn mesh_of(at: BufferAt) -> usize {
    match at {
        BufferAt::List { mesh, .. } | BufferAt::Vbib { mesh, .. } | BufferAt::ToolsVbib { mesh, .. } => mesh,
    }
}

// A draw call's index buffer, or its vertex buffer `h`.
pub(crate) fn bound(old_form: bool, mesh: usize, index: bool, h: u64) -> Option<BufferAt> {
    let buffer = usize::try_from(h).ok()?;
    Some(match (old_form, index) {
        (true, index) => BufferAt::Vbib { mesh, index, buffer },
        (false, true) => BufferAt::List { mesh, list: BufferList::Index, buffer },
        (false, false) => BufferAt::List { mesh, list: BufferList::Vertex, buffer },
    })
}

/// A replacement buffer: where, its element count and its bytes.
type Edit<'d> = (BufferAt, u32, &'d [u8]);

impl Model<'_> {
    fn work(&self) -> Work {
        Work { blocks: HashMap::new(), left: self.heap_left, limit: self.heap_left }
    }

    fn scanned(&self, block: usize, w: &mut Work) -> Result<Rc<[Vec<VbibEntry>; 2]>> {
        if let Some(s) = w.blocks.get(&block) {
            return Ok(Rc::clone(s));
        }
        let b = self.block(block).ok_or(Error::Vbib { index: block, reason: "null block" })?;
        let s = Rc::new(vbib::scan(b).map_err(|reason| Error::Vbib { index: block, reason })?);
        w.charge(s.iter().map(Vec::len).sum::<usize>().saturating_mul(size_of::<VbibEntry>()))?;
        w.blocks.insert(block, Rc::clone(&s));
        Ok(s)
    }

    fn mesh_buffers(&self, m: usize, w: &mut Work, out: &mut Vec<BufferInfo>) -> Result<()> {
        let Some(slot) = self.meshes.get(m) else { return Ok(()) };
        let e = &slot.entry;
        for (list, bufs) in [(BufferList::Vertex, &e.vertex_buffers), (BufferList::Index, &e.index_buffers), (BufferList::Tools, &e.tools_buffers)] {
            for (b, d) in bufs.iter().enumerate() {
                let Some(block) = usize::try_from(d.block).ok().filter(|&i| self.block(i).is_some()) else { continue };
                w.charge(info_cost(d.layout.len()))?;
                let layout = d.vertex_layout();
                let other = d.index_sequence || d.meshlet_version.is_some_and(|v| v & 0xFF != 0xFF);
                out.push(BufferInfo {
                    at: BufferAt::List { mesh: m, list, buffer: b },
                    block,
                    count: d.element_count,
                    stride: d.element_size,
                    codec: Codec { coded: d.coded, zstd: d.zstd, vertex: layout.is_some(), other },
                    layout,
                    stored: self.block(block).map_or(0, <[u8]>::len),
                });
            }
        }
        for (block, tools) in [(e.vbib_block, false), (e.tools_vbib_block, true)] {
            let Ok(block) = usize::try_from(block) else { continue };
            let lists = self.scanned(block, w)?;
            let bytes = self.block(block).unwrap_or_default();
            for (index, list) in [(false, &lists[0]), (true, &lists[1])] {
                for (b, x) in list.iter().enumerate() {
                    let at = match (tools, index) {
                        (false, _) => BufferAt::Vbib { mesh: m, index, buffer: b },
                        (true, false) => BufferAt::ToolsVbib { mesh: m, buffer: b },
                        (true, true) => continue,
                    };
                    let (attrs, data) = x.buffer(bytes);
                    w.charge(info_cost(attrs.len() / 56))?;
                    let layout = vbib::layout(x.size_field, &vbib::attributes(attrs));
                    out.push(BufferInfo {
                        at,
                        block,
                        count: x.count,
                        stride: x.size_field & vbib::SIZE_MASK,
                        codec: Codec {
                            coded: x.size_field & vbib::FLAG_RAW == 0,
                            zstd: x.size_field & vbib::FLAG_ZSTD != 0,
                            vertex: layout.is_some(),
                            other: false,
                        },
                        layout,
                        stored: data.len(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Every buffer of every mesh, in `CTRL` order (buffer lists, then the old layout's vertex, index and tools
    /// buffers). Each old-layout block is read once; the work counts against the model's heap budget.
    pub fn buffers(&self) -> Result<Vec<BufferInfo>> {
        let mut w = self.work();
        let mut out = Vec::new();
        for m in 0..self.meshes.len() {
            self.mesh_buffers(m, &mut w, &mut out)?;
        }
        Ok(out)
    }

    pub(crate) fn mesh_infos(&self, mesh: usize) -> Result<Vec<BufferInfo>> {
        let mut out = Vec::new();
        self.mesh_buffers(mesh, &mut self.work(), &mut out)?;
        Ok(out)
    }

    fn buffer_info(&self, at: BufferAt) -> Result<BufferInfo> {
        self.mesh_infos(mesh_of(at))?.into_iter().find(|b| b.at == at).ok_or(Error::NoBuffer(at))
    }

    fn stored(&self, info: &BufferInfo) -> Result<&[u8]> {
        let bytes = self.block(info.block).unwrap_or_default();
        let (list, buffer) = match info.at {
            BufferAt::List { .. } => return Ok(bytes),
            BufferAt::Vbib { index, buffer, .. } => (usize::from(index), buffer),
            BufferAt::ToolsVbib { buffer, .. } => (0, buffer),
        };
        let lists = vbib::scan(bytes).map_err(|reason| Error::Vbib { index: info.block, reason })?;
        let e = lists[list].get(buffer).ok_or(Error::NoBuffer(info.at))?;
        Ok(e.buffer(bytes).1)
    }

    /// A buffer's bytes as the engine has them after loading: exactly `count * stride`.
    pub fn decode_buffer(&self, at: BufferAt) -> Result<Vec<u8>> {
        self.decode_info(&self.buffer_info(at)?)
    }

    pub(crate) fn decode_info(&self, info: &BufferInfo) -> Result<Vec<u8>> {
        decode_stored(self.stored(info)?, info.count, info.stride, info.codec, self.limits.buffer_limit())
            .map_err(|source| Error::Buffer { at: info.at, source })
    }

    // Every draw call of a mesh, with its object and draw position.
    fn draw_calls(&self, mesh: usize) -> Result<Vec<(usize, usize, DrawCall)>> {
        let Some(m) = self.mesh(mesh) else { return Ok(Vec::new()) };
        Ok(m.scene_objects()?.into_iter().enumerate().flat_map(|(o, so)| so.draw_calls.into_iter().enumerate().map(move |(d, dc)| (o, d, dc))).collect())
    }

    /// Checks every draw call of a mesh against its buffers: the index range lies in the index buffer, and every
    /// index it draws, plus the base vertex, lies in each vertex buffer it binds.
    pub fn check_draw_calls(&self, mesh: usize) -> Result<()> {
        let infos = self.mesh_infos(mesh)?;
        let mut indices = HashMap::new();
        for (o, d, dc) in self.draw_calls(mesh)? {
            self.check_draw(mesh, &dc, &infos, None, &mut indices).map_err(|reason| Error::DrawCall { mesh, object: o, draw: d, reason })?;
        }
        Ok(())
    }

    fn check_draw(
        &self,
        mesh: usize,
        dc: &DrawCall,
        infos: &[BufferInfo],
        edit: Option<Edit<'_>>,
        indices: &mut HashMap<BufferAt, Vec<u8>>,
    ) -> Result<(), &'static str> {
        let old = self.meshes.get(mesh).is_some_and(|s| s.entry.vbib_block >= 0);
        let info = |at: BufferAt| infos.iter().find(|b| b.at == at);
        let mut vertices = u64::MAX;
        for &h in &dc.vertex_buffers {
            let at = bound(old, mesh, false, h).ok_or("binds a vertex buffer that does not exist")?;
            let count = match edit {
                Some((e, count, _)) if e == at => count,
                _ => info(at).ok_or("binds a vertex buffer that does not exist")?.count,
            };
            vertices = vertices.min(u64::from(count));
        }
        let at = bound(old, mesh, true, dc.index_buffer).ok_or("binds an index buffer that does not exist")?;
        let stride = info(at).ok_or("binds an index buffer that does not exist")?.stride as usize;
        let data: &[u8] = match edit {
            Some((e, _, data)) if e == at => data,
            _ => {
                if let std::collections::hash_map::Entry::Vacant(v) = indices.entry(at) {
                    v.insert(self.decode_buffer(at).map_err(|_| "its index buffer does not decode")?);
                }
                indices.get(&at).map_or(&[][..], Vec::as_slice)
            }
        };
        let (start, count, base) = (usize::try_from(dc.start_index), usize::try_from(dc.index_count), u64::try_from(dc.base_vertex));
        let (Ok(start), Ok(count), Ok(base)) = (start, count, base) else { return Err("a negative start, count or base vertex") };
        let range = start.checked_add(count).and_then(|e| Some(start.checked_mul(stride)?..e.checked_mul(stride)?));
        let drawn = range.and_then(|r| data.get(r)).ok_or("its index range runs past its index buffer")?;
        let largest = match stride {
            2 => drawn.as_chunks::<2>().0.iter().map(|c| u64::from(u16::from_le_bytes(*c))).max(),
            4 => drawn.as_chunks::<4>().0.iter().map(|c| u64::from(u32::from_le_bytes(*c))).max(),
            _ => return Err("its index buffer has an element size other than 2 or 4"),
        };
        if largest.is_some_and(|l| l.saturating_add(base) >= vertices) {
            return Err("it draws an index past its vertex buffer");
        }
        Ok(())
    }

    /// Replaces a buffer's bytes (a whole number of elements; the count follows) under its own flags. Bytes equal
    /// to the decoded buffer change nothing, so the stored bytes stay Valve's. A new element count is written to the
    /// buffer's description and to every draw call that binds the buffer, which must draw all of it (base vertex
    /// or start index 0, count equal to the old count); otherwise the edit is refused. Draw calls the edit touches
    /// are checked as [`Model::check_draw_calls`] checks them. Bounds are not changed. A vertex buffer's new count may not pass another vertex buffer bound by the same draw call. On an error the model is unchanged.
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
        let mesh = mesh_of(at);
        let old = self.meshes.get(mesh).is_some_and(|s| s.entry.vbib_block >= 0);
        let index = matches!(at, BufferAt::List { list: BufferList::Index, .. } | BufferAt::Vbib { index: true, .. });
        let mut counts = Vec::new();
        if !matches!(at, BufferAt::ToolsVbib { .. } | BufferAt::List { list: BufferList::Tools, .. }) {
            let infos = self.mesh_infos(mesh)?;
            let mut indices = HashMap::new();
            for (o, d, mut dc) in self.draw_calls(mesh)? {
                let binds = if index {
                    bound(old, mesh, true, dc.index_buffer) == Some(at)
                } else {
                    dc.vertex_buffers.iter().any(|&h| bound(old, mesh, false, h) == Some(at))
                };
                if !binds {
                    continue;
                }
                let refuse = |reason| Error::DrawCall { mesh, object: o, draw: d, reason };
                if count != info.count {
                    let (first, drawn, key) =
                        if index { (dc.start_index, &mut dc.index_count, "m_nIndexCount") } else { (dc.base_vertex, &mut dc.vertex_count, "m_nVertexCount") };
                    if first != 0 || *drawn != i64::from(info.count) {
                        return Err(refuse("it draws part of the buffer, so a new element count is ambiguous"));
                    }
                    *drawn = i64::from(count);
                    // A draw call draws no more vertices than any buffer it binds holds.
                    let short = |h: &u64| bound(old, mesh, false, *h).is_some_and(|b| b != at && infos.iter().any(|i| i.at == b && i.count < count));
                    if !index && dc.vertex_buffers.iter().any(short) {
                        return Err(refuse("it binds another vertex buffer with fewer elements than the new count"));
                    }
                    counts.push(s2_kv3::Path::root().key("m_sceneObjects").index(o).key("m_drawCalls").index(d).key(key));
                }
                if index || count < info.count {
                    self.check_draw(mesh, &dc, &infos, Some((at, count, data)), &mut indices).map_err(refuse)?;
                }
            }
        }
        let stored = encode_stored(data, info.stride, info.codec).map_err(|source| Error::Buffer { at, source })?;
        // Everything below may fail halfway; the model is put back as it was then.
        let saved = self.clone();
        let done = self.store_buffer(at, &info, count, stored, &counts);
        if done.is_err() {
            *self = saved;
        }
        done
    }

    fn store_buffer(&mut self, at: BufferAt, info: &BufferInfo, count: u32, stored: Vec<u8>, counts: &[s2_kv3::Path]) -> Result<()> {
        let mesh = mesh_of(at);
        if !counts.is_empty() {
            let mdat = self.meshes.get(mesh).map(|s| s.mdat).ok_or(Error::NoBuffer(at))?;
            let b = self.mdats.get_mut(mdat).ok_or(Error::NoBuffer(at))?;
            let index = b.index;
            let doc = b.doc_mut();
            for path in counts {
                doc.set_number(path, s2_kv3::Number::Int(i64::from(count))).map_err(|source| Error::Edit { index, source })?;
            }
        }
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
                let mut v = self
                    .block(info.block)
                    .ok_or(Error::NoBuffer(at))
                    .and_then(|b| Vbib::parse(b).map_err(|reason| Error::Vbib { index: info.block, reason }))?;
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

    const VERTEX: Codec = Codec { coded: true, zstd: false, vertex: true, other: false };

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
        let zonly = Codec { coded: false, ..tools };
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
        assert!(matches!(decode_stored(&enc[..10], 20, 20, Codec { coded: false, ..VERTEX }, 1 << 20), Err(CodecError::Size { .. })));
        assert!(matches!(encode_stored(&raw[..7], 20, VERTEX), Err(CodecError::Length { .. })));
    }
}
