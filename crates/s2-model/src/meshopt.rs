//! The two buffer codecs the game uses: meshopt's vertex codec (versions 0 and 1) and index codec (versions 0 and 1).
//!
//! The decoders follow `meshsystem.dll` (`sub_180131CB0` and its block decoder `sub_180130ED0` for vertices,
//! `sub_18012E8A0` for indices) and refuse what would make them read past the stream. In version 1, a byte group of
//! 1-bit values keeps its first value in the low bit of each byte (`sub_180130000` reverses the bits).
//!
//! The encoders make Valve's bytes: vertices at the compiler's version and level ([`COMPILER_VERSION`],
//! [`COMPILER_LEVEL`]) or at a stream's own version, indices as version 1.

use crate::error::{CodecError, Result};

const VERTEX_HEADER: u8 = 0xA0;
const INDEX_HEADER: u8 = 0xE0;
const BLOCK_BYTES: usize = 8192;
const BLOCK_MAX: usize = 256;
const GROUP: usize = 16;
// The decoder wants this many bytes left before every byte group.
const GROUP_LIMIT: usize = 24;
const TAIL_MIN_V0: usize = 32;
const TAIL_MIN_V1: usize = 24;
const BITS_V0: [u32; 4] = [0, 2, 4, 8];
const BITS_V1: [u32; 5] = [0, 1, 2, 4, 8];
/// The vertex stream version the compiler writes (`gameinfo` `EncodeVertexBufferVersion`).
pub const COMPILER_VERSION: u8 = 1;
/// The vertex encoder level the compiler uses (`gameinfo` `EncodeVertexBufferLevel`).
pub const COMPILER_LEVEL: u8 = 3;

fn bad(what: &'static str) -> crate::Error {
    crate::Error::Codec(CodecError::Stream(what))
}

/// A stream reader that never reads past its end.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn left(&self) -> usize {
        self.data.len().saturating_sub(self.at)
    }

    fn byte(&mut self) -> Result<u8> {
        let b = *self.data.get(self.at).ok_or_else(|| bad("stream ends early"))?;
        self.at += 1;
        Ok(b)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.data.len()).ok_or_else(|| bad("stream ends early"))?;
        let s = self.data.get(self.at..end).ok_or_else(|| bad("stream ends early"))?;
        self.at = end;
        Ok(s)
    }
}

fn block_size(stride: usize) -> usize {
    ((BLOCK_BYTES / stride) & !(GROUP - 1)).min(BLOCK_MAX)
}

fn unzigzag8(v: u8) -> u8 {
    (v >> 1) ^ (v & 1).wrapping_neg()
}

fn zigzag8(v: u8) -> u8 {
    (v << 1) ^ ((v as i8) >> 7) as u8
}

fn unzigzag16(v: u16) -> u16 {
    (v >> 1) ^ (v & 1).wrapping_neg()
}

/// The version of a vertex stream, if the stream starts with a vertex header.
pub fn vertex_version(stream: &[u8]) -> Option<u8> {
    stream.first().filter(|b| *b & 0xF0 == VERTEX_HEADER).map(|b| b & 0x0F)
}

/// The version of an index stream, if the stream starts with an index header.
pub fn index_version(stream: &[u8]) -> Option<u8> {
    stream.first().filter(|b| *b & 0xF0 == INDEX_HEADER).map(|b| b & 0x0F)
}

fn check_stride(stride: usize) -> Result<()> {
    if stride == 0 || stride > 256 || !stride.is_multiple_of(4) {
        return Err(crate::Error::Codec(CodecError::Stride(stride)));
    }
    Ok(())
}

fn alloc(total: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    out.try_reserve_exact(total).map_err(|_| crate::Error::Codec(CodecError::TooLarge(total as u64)))?;
    Ok(out)
}

/// Decodes a vertex stream into `count * stride` bytes.
pub fn decode_vertices(stream: &[u8], count: usize, stride: usize) -> Result<Vec<u8>> {
    check_stride(stride)?;
    let total = count.checked_mul(stride).ok_or_else(|| bad("vertex count overflows"))?;
    let (&head, rest) = stream.split_first().ok_or_else(|| bad("empty vertex stream"))?;
    if head & 0xF0 != VERTEX_HEADER || head & 0x0F > 1 {
        return Err(crate::Error::Codec(CodecError::Version(head)));
    }
    let v1 = head & 0x0F == 1;
    let tail_size = stride + if v1 { stride / 4 } else { 0 };
    let pad = tail_size.max(if v1 { TAIL_MIN_V1 } else { TAIL_MIN_V0 });
    if rest.len() < pad {
        return Err(bad("vertex stream shorter than its tail"));
    }
    let per = block_size(stride);
    // Every block takes a minimum of input, so a short stream cannot ask for a large buffer.
    if min_input(count, per, stride, v1) > rest.len() - pad {
        return Err(bad("vertex stream too short for its count"));
    }
    let tail = &rest[rest.len() - tail_size..];
    let mut last = [0u8; 256];
    last[..stride].copy_from_slice(&tail[..stride]);
    let channels = &tail[stride..];
    let mut out = alloc(total)?;
    out.resize(total, 0);
    let mut r = Reader { data: rest, at: 0 };
    let mut done = 0;
    while done < count {
        let n = per.min(count - done);
        let dst = &mut out[done * stride..(done + n) * stride];
        vertex_block(&mut r, dst, n, stride, &mut last, v1.then_some(channels))?;
        done += n;
    }
    if r.left() != pad {
        return Err(bad("vertex stream does not end at its tail"));
    }
    Ok(out)
}

// The fewest stream bytes `count` vertices take: a v1 block has `stride / 4` control bytes (all-zero planes
// cost nothing more), a v0 block one header byte per 4 groups of each of its `stride` planes.
fn min_input(count: usize, per: usize, stride: usize, v1: bool) -> usize {
    let block = |n: usize| if v1 { stride / 4 } else { stride * n.div_ceil(GROUP).div_ceil(4) };
    let (full, rest) = (count / per, count % per);
    let last = if rest > 0 { block(rest) } else { 0 };
    full.saturating_mul(block(per)).saturating_add(last)
}

fn vertex_block(r: &mut Reader<'_>, dst: &mut [u8], n: usize, stride: usize, last: &mut [u8; 256], channels: Option<&[u8]>) -> Result<()> {
    let aligned = (n + GROUP - 1) & !(GROUP - 1);
    let control = match channels {
        Some(_) => r.take(stride / 4)?,
        None => &[][..],
    };
    // Four byte planes of `n` bytes; a plane decodes `aligned` bytes, spilling into the next one's room.
    let mut planes = vec![0u8; 3 * n + aligned];
    for k in (0..stride).step_by(4) {
        let ctrl_byte = control.get(k / 4).copied().unwrap_or(0);
        for j in 0..4 {
            let ctrl = (ctrl_byte >> (j * 2)) & 3;
            let plane = &mut planes[j * n..];
            match ctrl {
                3 => plane[..n].copy_from_slice(r.take(n)?),
                2 => plane[..n].fill(0),
                _ => {
                    let bits: &[u32] = if channels.is_some() { &BITS_V1[usize::from(ctrl)..] } else { &BITS_V0 };
                    bytes(r, &mut plane[..aligned], bits)?;
                }
            }
        }
        let channel = channels.map_or(0, |c| c.get(k / 4).copied().unwrap_or(0));
        let lv = &mut last[k..k + 4];
        match channel & 3 {
            0 => {
                for j in 0..4 {
                    let mut p = lv[j];
                    for i in 0..n {
                        p = p.wrapping_add(unzigzag8(planes[j * n + i]));
                        dst[i * stride + k + j] = p;
                    }
                    lv[j] = p;
                }
            }
            1 => {
                for h in 0..2 {
                    let mut p = u16::from_le_bytes([lv[2 * h], lv[2 * h + 1]]);
                    for i in 0..n {
                        let v = u16::from_le_bytes([planes[2 * h * n + i], planes[(2 * h + 1) * n + i]]);
                        p = p.wrapping_add(unzigzag16(v));
                        let at = i * stride + k + 2 * h;
                        dst[at..at + 2].copy_from_slice(&p.to_le_bytes());
                    }
                    lv[2 * h..2 * h + 2].copy_from_slice(&p.to_le_bytes());
                }
            }
            2 => {
                let rot = (32 - u32::from(channel >> 4)) & 31;
                let mut p = u32::from_le_bytes([lv[0], lv[1], lv[2], lv[3]]);
                for i in 0..n {
                    let v = u32::from_le_bytes([planes[i], planes[n + i], planes[2 * n + i], planes[3 * n + i]]);
                    p ^= v.rotate_left(rot);
                    dst[i * stride + k..i * stride + k + 4].copy_from_slice(&p.to_le_bytes());
                }
                lv.copy_from_slice(&p.to_le_bytes());
            }
            _ => return Err(bad("unknown vertex channel")),
        }
    }
    Ok(())
}

// One plane: a 2-bit width per 16-byte group, then the groups.
fn bytes(r: &mut Reader<'_>, out: &mut [u8], bits: &[u32]) -> Result<()> {
    let groups = out.len() / GROUP;
    let header = r.take(groups.div_ceil(4))?;
    for (g, chunk) in out.as_chunks_mut::<GROUP>().0.iter_mut().enumerate() {
        if r.left() < GROUP_LIMIT {
            return Err(bad("vertex stream ends inside a byte group"));
        }
        let code = (header[g / 4] >> ((g % 4) * 2)) & 3;
        let b = *bits.get(usize::from(code)).ok_or_else(|| bad("bad byte group width"))?;
        group(r, chunk, b)?;
    }
    Ok(())
}

fn group(r: &mut Reader<'_>, out: &mut [u8], bits: u32) -> Result<()> {
    match bits {
        0 => out.fill(0),
        8 => out.copy_from_slice(r.take(GROUP)?),
        _ => {
            let packed = r.take(2 * bits as usize)?;
            let sentinel = (1u8 << bits) - 1;
            let per = 8 / bits as usize;
            for (i, slot) in out.iter_mut().enumerate() {
                // 1-bit groups run from the low bit up, the others from the high bits down.
                let shift = if bits == 1 { i % per } else { 8 - bits as usize * (i % per + 1) };
                let enc = (packed[i / per] >> shift) & sentinel;
                *slot = if enc == sentinel { r.byte()? } else { enc };
            }
        }
    }
    Ok(())
}

/// Encodes vertices of `stride` bytes as the compiler does: version [`COMPILER_VERSION`] at level [`COMPILER_LEVEL`].
pub fn encode_vertices(data: &[u8], stride: usize) -> Result<Vec<u8>> {
    encode_vertices_with(data, stride, COMPILER_VERSION, COMPILER_LEVEL)
}

/// Encodes vertices of `stride` bytes as a stream of `version` (0 or 1). `level` (0 to 3; higher acts as 3)
/// decides how hard version 1 looks for channels: 2 tries 16-bit deltas, 3 also rotated 32-bit xor.
pub fn encode_vertices_with(data: &[u8], stride: usize, version: u8, level: u8) -> Result<Vec<u8>> {
    check_stride(stride)?;
    if version > 1 {
        return Err(crate::Error::Codec(CodecError::Version(VERTEX_HEADER | version)));
    }
    if !data.len().is_multiple_of(stride) {
        return Err(bad("vertex data is not a whole number of vertices"));
    }
    let v1 = version == 1;
    let count = data.len() / stride;
    let mut out = vec![VERTEX_HEADER | version];
    let mut first = [0u8; 256];
    if let Some(f) = data.get(..stride) {
        first[..stride].copy_from_slice(f);
    }
    let mut last = first;
    let per = block_size(stride);
    let mut channels = [0u8; 64];
    if v1 && level > 1 && count > 1 {
        for k in (0..stride).step_by(4) {
            let rot = if level >= 3 { estimate_rotate(data, count, stride, k) } else { 0 };
            channels[k / 4] = estimate_channel(data, count, stride, k, per, if level >= 3 { 3 } else { 2 }, rot);
        }
    }
    let mut start = 0;
    while start < count {
        let n = per.min(count - start);
        let block = &data[start * stride..(start + n) * stride];
        encode_vertex_block(&mut out, block, n, stride, &mut last, v1.then_some(&channels), level);
        start += n;
    }
    let tail = stride + if v1 { stride / 4 } else { 0 };
    out.resize(out.len() + tail.max(if v1 { TAIL_MIN_V1 } else { TAIL_MIN_V0 }) - tail, 0);
    out.extend_from_slice(&first[..stride]);
    if v1 {
        out.extend_from_slice(&channels[..stride / 4]);
    }
    Ok(out)
}

fn zigzag16(v: u16) -> u16 {
    (v << 1) ^ ((v as i16) >> 15) as u16
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

// Byte `k` of each vertex's delta under `channel`: 8-bit, 16-bit or rotated 32-bit xor.
fn encode_deltas(out: &mut [u8], data: &[u8], n: usize, stride: usize, last: &[u8], k: usize, channel: u8) {
    match channel & 3 {
        0 => {
            let mut p = last[k];
            for i in 0..n {
                let v = data[i * stride + k];
                out[i] = zigzag8(v.wrapping_sub(p));
                p = v;
            }
        }
        1 => {
            let (k0, ks) = (k & !1, (k & 1) * 8);
            let mut p = u16::from_le_bytes([last[k0], last[k0 + 1]]);
            for i in 0..n {
                let v = u16::from_le_bytes([data[i * stride + k0], data[i * stride + k0 + 1]]);
                out[i] = (zigzag16(v.wrapping_sub(p)) >> ks) as u8;
                p = v;
            }
        }
        _ => {
            let (k0, ks, rot) = (k & !3, (k & 3) * 8, u32::from(channel >> 4));
            let mut p = word(last, k0);
            for (i, o) in out[..n].iter_mut().enumerate() {
                let v = word(data, i * stride + k0);
                *o = ((v ^ p).rotate_left(rot) >> ks) as u8;
                p = v;
            }
        }
    }
}

fn estimate_bits(v: u8) -> usize {
    match v {
        0 => 0,
        1..=3 => 2,
        4..=15 => 4,
        _ => 8,
    }
}

// The xor rotation that leaves the fewest changing bits per 16 vertices.
fn estimate_rotate(data: &[u8], count: usize, stride: usize, k: usize) -> u8 {
    let mut sizes = [0usize; 8];
    let mut last = word(data, k);
    for g in (0..count).step_by(GROUP) {
        let mut bitg = 0u32;
        for i in g..(g + GROUP).min(count) {
            let v = word(data, i * stride + k);
            bitg |= v ^ last;
            last = v;
        }
        for (r, s) in sizes.iter_mut().enumerate() {
            *s += bitg.rotate_left(r as u32).to_le_bytes().iter().map(|&b| estimate_bits(b)).sum::<usize>();
        }
    }
    (1..8).fold(0, |best, r| if sizes[r] < sizes[best] { r } else { best }) as u8
}

// The channel for 4 bytes, measured on every third block.
fn estimate_channel(data: &[u8], count: usize, stride: usize, k: usize, per: usize, max_channel: usize, rot: u8) -> u8 {
    let mut block = [0u8; BLOCK_MAX];
    let mut sizes = [0usize; 3];
    for i in (0..count).step_by(per * 3) {
        let n = per.min(count - i);
        let aligned = (n + GROUP - 1) & !(GROUP - 1);
        let from = if i == 0 { 0 } else { i - 1 } * stride;
        let last = &data[from..from + stride];
        block[n..aligned].fill(0);
        for (channel, size) in sizes.iter_mut().enumerate().take(max_channel) {
            for j in 0..4 {
                encode_deltas(&mut block, &data[i * stride..], n, stride, last, k + j, channel as u8 | (rot << 4));
                for g in (0..n).step_by(GROUP) {
                    let chunk = &block[g..g + GROUP];
                    *size += [1, 2, 4, 8].iter().map(|&b| measure(chunk, b)).min().unwrap_or(GROUP);
                }
            }
        }
    }
    let best = (1..max_channel).fold(0, |best, c| if sizes[c] < sizes[best] { c } else { best });
    if best == 2 {
        2 | (rot << 4)
    } else {
        best as u8
    }
}

// The control of one byte plane: 0 or 1 picks the widths, 2 is all zero, 3 is literal.
fn estimate_control(plane: &[u8], n: usize, level: u8) -> u8 {
    if plane.iter().all(|&b| b == 0) {
        return 2;
    }
    if level == 0 {
        return 1;
    }
    let header = (plane.len() / GROUP).div_ceil(4);
    let (mut est0, mut est1) = (header, header);
    for chunk in plane.as_chunks::<GROUP>().0 {
        let s124 = [1, 2, 4].iter().map(|&b| measure(chunk, b)).min().unwrap_or(GROUP);
        est0 += s124.min(measure(chunk, 0));
        est1 += s124.min(measure(chunk, 8));
    }
    if est0 < n || est1 < n {
        u8::from(est0 >= est1)
    } else {
        3
    }
}

fn encode_vertex_block(out: &mut Vec<u8>, data: &[u8], n: usize, stride: usize, last: &mut [u8; 256], channels: Option<&[u8; 64]>, level: u8) {
    let aligned = (n + GROUP - 1) & !(GROUP - 1);
    let mut plane = [0u8; BLOCK_MAX];
    let control_at = out.len();
    if channels.is_some() {
        out.resize(control_at + stride / 4, 0);
    }
    for k in 0..stride {
        encode_deltas(&mut plane, data, n, stride, &last[..], k, channels.map_or(0, |c| c[k / 4]));
        let mut ctrl = 0;
        if channels.is_some() {
            ctrl = estimate_control(&plane[..aligned], n, level);
            out[control_at + k / 4] |= ctrl << ((k % 4) * 2);
        }
        match (ctrl, channels.is_some()) {
            (3, _) => out.extend_from_slice(&plane[..n]),
            (2, _) => {}
            (_, true) => encode_plane(out, &plane[..aligned], &BITS_V1[usize::from(ctrl)..usize::from(ctrl) + 4]),
            (_, false) => encode_plane(out, &plane[..aligned], &BITS_V0),
        }
    }
    last[..stride].copy_from_slice(&data[(n - 1) * stride..n * stride]);
}

fn measure(g: &[u8], bits: u32) -> usize {
    match bits {
        0 if g.iter().all(|&b| b == 0) => 0,
        0 => usize::MAX,
        8 => GROUP,
        _ => {
            let sentinel = (1u8 << bits) - 1;
            2 * bits as usize + g.iter().filter(|&&b| b >= sentinel).count()
        }
    }
}

// One plane under the four widths `bits` gives: the smallest wins; a tie goes to the previous group's width
// unless the current pick is 8 bits.
fn encode_plane(out: &mut Vec<u8>, plane: &[u8], bits: &[u32]) {
    let header_at = out.len();
    out.resize(header_at + (plane.len() / GROUP).div_ceil(4), 0);
    let mut last_bits = None;
    for (g, chunk) in plane.as_chunks::<GROUP>().0.iter().enumerate() {
        let mut code = 3;
        let mut best = measure(chunk, bits[3]);
        for (c, &b) in bits.iter().enumerate().take(3) {
            let size = measure(chunk, b);
            if size < best || (size == best && last_bits == Some(b) && bits[code] != 8) {
                (code, best) = (c, size);
            }
        }
        let b = bits[code];
        last_bits = Some(b);
        out[header_at + g / 4] |= (code as u8) << ((g % 4) * 2);
        match b {
            0 => {}
            8 => out.extend_from_slice(chunk),
            _ => {
                let sentinel = (1u8 << b) - 1;
                for part in chunk.chunks_exact(8 / b as usize) {
                    let byte = part.iter().fold(0u8, |byte, &v| (byte << b) | v.min(sentinel));
                    out.push(if b == 1 { byte.reverse_bits() } else { byte });
                }
                out.extend(chunk.iter().filter(|&&v| v >= sentinel));
            }
        }
    }
}

struct Fifo {
    edges: [[u32; 2]; 16],
    edge_at: usize,
    verts: [u32; 16],
    vert_at: usize,
    // Encoder only: slots it treats as cleared after a reset, which the decoder still holds.
    stale: [bool; 16],
}

impl Fifo {
    fn new() -> Self {
        Fifo { edges: [[u32::MAX; 2]; 16], edge_at: 0, verts: [u32::MAX; 16], vert_at: 0, stale: [false; 16] }
    }

    fn push_edge(&mut self, a: u32, b: u32) {
        self.edges[self.edge_at] = [a, b];
        self.edge_at = (self.edge_at + 1) & 15;
    }

    fn push_vert(&mut self, v: u32, cond: bool) {
        self.verts[self.vert_at] = v;
        self.stale[self.vert_at] = false;
        self.vert_at = (self.vert_at + usize::from(cond)) & 15;
    }

    // The vertex `back` places behind the write position (1 is the newest).
    fn vert(&self, back: usize) -> u32 {
        self.verts[self.vert_at.wrapping_sub(back) & 15]
    }

    // The edge `back` places behind the newest.
    fn edge(&self, back: usize) -> [u32; 2] {
        self.edges[self.edge_at.wrapping_sub(1 + back) & 15]
    }
}

fn varint(r: &mut Reader<'_>) -> Result<u32> {
    let lead = r.byte()?;
    if lead < 128 {
        return Ok(u32::from(lead));
    }
    let mut v = u32::from(lead & 127);
    let mut shift = 7u32;
    for _ in 0..4 {
        let g = r.byte()?;
        v |= u32::from(g & 127).wrapping_shl(shift);
        shift += 7;
        if g < 128 {
            break;
        }
    }
    Ok(v)
}

fn index_delta(r: &mut Reader<'_>, last: u32) -> Result<u32> {
    let v = varint(r)?;
    Ok(last.wrapping_add((v >> 1) ^ (v & 1).wrapping_neg()))
}

/// Decodes an index stream into `count` indices of `size` bytes (2 or 4).
pub fn decode_indices(stream: &[u8], count: usize, size: usize) -> Result<Vec<u8>> {
    if size != 2 && size != 4 {
        return Err(crate::Error::Codec(CodecError::Stride(size)));
    }
    if !count.is_multiple_of(3) {
        return Err(bad("index count is not a multiple of 3"));
    }
    let tris = count / 3;
    if stream.len() < tris.saturating_add(17) {
        return Err(bad("index stream shorter than its codes and table"));
    }
    let head = stream[0];
    if head & 0xF0 != INDEX_HEADER || head & 0x0F > 1 {
        return Err(crate::Error::Codec(CodecError::Version(head)));
    }
    let fecmax = if head & 0x0F >= 1 { 13 } else { 15 };
    let table_at = stream.len() - 16;
    let table = &stream[table_at..];
    let codes = &stream[1..1 + tris];
    let mut r = Reader { data: &stream[..table_at], at: 1 + tris };
    let mut out = alloc(count.checked_mul(size).ok_or_else(|| bad("index count overflows"))?)?;
    let mut f = Fifo::new();
    let (mut next, mut last) = (0u32, 0u32);
    for &code in codes {
        let (a, b, c);
        if code < 0xF0 {
            [a, b] = f.edge(usize::from(code >> 4));
            let fec = code & 15;
            if fec < fecmax {
                let cf = f.vert(1 + usize::from(fec));
                c = if fec == 0 { next } else { cf };
                next = next.wrapping_add(u32::from(fec == 0));
                f.push_vert(c, fec == 0);
            } else {
                c = match fec {
                    13 => last.wrapping_sub(1),
                    14 => last.wrapping_add(1),
                    _ => index_delta(&mut r, last)?,
                };
                last = c;
                f.push_vert(c, true);
            }
            f.push_edge(c, b);
            f.push_edge(a, c);
        } else if code < 0xFE {
            let aux = table[usize::from(code & 15)];
            let (feb, fec) = (usize::from(aux >> 4), usize::from(aux & 15));
            a = next;
            next = next.wrapping_add(1);
            b = if feb == 0 { next } else { f.vert(feb) };
            next = next.wrapping_add(u32::from(feb == 0));
            c = if fec == 0 { next } else { f.vert(fec) };
            next = next.wrapping_add(u32::from(fec == 0));
            f.push_vert(a, true);
            f.push_vert(b, feb == 0);
            f.push_vert(c, fec == 0);
            f.push_edge(b, a);
            f.push_edge(c, b);
            f.push_edge(a, c);
        } else {
            let aux = r.byte()?;
            let fea = if code == 0xFE { 0 } else { 15 };
            let (feb, fec) = (usize::from(aux >> 4), usize::from(aux & 15));
            if aux == 0 {
                next = 0;
            }
            let mut take = || {
                let v = next;
                next = next.wrapping_add(1);
                v
            };
            let mut a0 = if fea == 0 { take() } else { 0 };
            let mut b0 = if feb == 0 { take() } else { f.vert(feb) };
            let mut c0 = if fec == 0 { take() } else { f.vert(fec) };
            if fea == 15 {
                a0 = index_delta(&mut r, last)?;
                last = a0;
            }
            if feb == 15 {
                b0 = index_delta(&mut r, last)?;
                last = b0;
            }
            if fec == 15 {
                c0 = index_delta(&mut r, last)?;
                last = c0;
            }
            (a, b, c) = (a0, b0, c0);
            f.push_vert(a, true);
            f.push_vert(b, feb == 0 || feb == 15);
            f.push_vert(c, fec == 0 || fec == 15);
            f.push_edge(b, a);
            f.push_edge(c, b);
            f.push_edge(a, c);
        }
        for v in [a, b, c] {
            if size == 2 {
                out.extend_from_slice(&(v as u16).to_le_bytes());
            } else {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    if r.at != table_at {
        return Err(bad("index stream does not end at its table"));
    }
    Ok(out)
}

const CODE_AUX: [u8; 16] = [0x00, 0x76, 0x87, 0x56, 0x67, 0x78, 0xa9, 0x86, 0x65, 0x89, 0x68, 0x98, 0x01, 0x69, 0x00, 0x00];

fn put_varint(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let more = v > 127;
        out.push((v & 127) as u8 | if more { 128 } else { 0 });
        v >>= 7;
        if !more {
            return;
        }
    }
}

fn put_index(out: &mut Vec<u8>, v: u32, last: u32) {
    let d = v.wrapping_sub(last);
    put_varint(out, (d << 1) ^ ((d as i32) >> 31) as u32);
}

/// Encodes indices of `size` bytes (2 or 4) as a version 1 stream that decodes to them in order
/// (meshopt's own encoder may rotate triangles).
pub fn encode_indices(data: &[u8], size: usize) -> Result<Vec<u8>> {
    let idx: Vec<u32> = match size {
        2 => data.as_chunks::<2>().0.iter().map(|c| u32::from(u16::from_le_bytes(*c))).collect(),
        4 => data.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect(),
        _ => return Err(crate::Error::Codec(CodecError::Stride(size))),
    };
    if !data.len().is_multiple_of(size) || !idx.len().is_multiple_of(3) {
        return Err(bad("index data is not whole triangles"));
    }
    let mut codes = Vec::with_capacity(idx.len() / 3);
    let mut body = Vec::new();
    let mut f = Fifo::new();
    let (mut next, mut last) = (0u32, 0u32);
    let find_vert = |f: &Fifo, v: u32| (0..16).find(|&i| f.vert(1 + i) == v && !f.stale[f.vert_at.wrapping_sub(1 + i) & 15]);
    for t in idx.as_chunks::<3>().0 {
        // Triangles are never rotated, so the decoded indices equal the input in order.
        let edge = (0..15).find(|&i| f.edge(i) == [t[0], t[1]]);
        let [a, b, c] = [t[0], t[1], t[2]];
        match edge {
            Some(fe) => {
                let mut fec = match find_vert(&f, c) {
                    Some(i) if (1..13).contains(&i) => i as u8,
                    _ if c == next => {
                        next = next.wrapping_add(1);
                        0
                    }
                    _ => 15,
                };
                if fec == 15 {
                    if c.wrapping_add(1) == last {
                        fec = 13;
                        last = c;
                    } else if c == last.wrapping_add(1) {
                        fec = 14;
                        last = c;
                    }
                }
                codes.push(((fe as u8) << 4) | fec);
                if fec == 15 {
                    put_index(&mut body, c, last);
                    last = c;
                }
                if fec == 0 || fec >= 13 {
                    f.push_vert(c, true);
                }
                f.push_edge(c, b);
                f.push_edge(a, c);
            }
            None => {
                let reset = a == 0 && b == 1 && c == 2 && next > 0;
                if reset {
                    // Valve's encoder forgets its vertices here; the decoder keeps them.
                    next = 0;
                    f.stale = [true; 16];
                }
                let (fb, fc) = (find_vert(&f, b), find_vert(&f, c));
                let mut fresh = |v: u32| {
                    if v == next {
                        next = next.wrapping_add(1);
                        0u8
                    } else {
                        15
                    }
                };
                let fea = fresh(a);
                // With `a` explicit, `b` taken from `next` could make the reset code 0x00.
                let feb = match fb {
                    Some(i) if i < 14 => i as u8 + 1,
                    _ if fea == 15 => 15,
                    _ => fresh(b),
                };
                let fec = match fc {
                    Some(i) if i < 14 => i as u8 + 1,
                    _ => fresh(c),
                };
                let aux = (feb << 4) | fec;
                match CODE_AUX.iter().position(|&x| x == aux) {
                    Some(i) if fea == 0 && i < 14 && !reset => codes.push(0xF0 | i as u8),
                    _ => {
                        codes.push(0xF0 | 14 | fea);
                        body.push(aux);
                    }
                }
                for (fe, v) in [(fea, a), (feb, b), (fec, c)] {
                    if fe == 15 {
                        put_index(&mut body, v, last);
                        last = v;
                    }
                }
                f.push_vert(a, true);
                f.push_vert(b, feb == 0 || feb == 15);
                f.push_vert(c, fec == 0 || fec == 15);
                f.push_edge(b, a);
                f.push_edge(c, b);
                f.push_edge(a, c);
            }
        }
    }
    let mut out = Vec::with_capacity(1 + codes.len() + body.len() + 16);
    out.push(INDEX_HEADER | 1);
    out.extend_from_slice(&codes);
    out.extend_from_slice(&body);
    out.extend_from_slice(&CODE_AUX);
    Ok(out)
}

/// The reference codec, for tests only.
#[cfg(test)]
pub(crate) mod reference {
    use meshopt::ffi;

    pub(crate) fn decode_vertices(s: &[u8], count: usize, stride: usize) -> Option<Vec<u8>> {
        let mut out = vec![0u8; count * stride];
        // SAFETY: `out` holds `count * stride` bytes and `s` is a valid slice.
        let r = unsafe { ffi::meshopt_decodeVertexBuffer(out.as_mut_ptr().cast(), count, stride, s.as_ptr(), s.len()) };
        (r == 0).then_some(out)
    }

    pub(crate) fn decode_indices(s: &[u8], count: usize, size: usize) -> Option<Vec<u8>> {
        let mut out = vec![0u8; count * size];
        // SAFETY: `out` holds `count * size` bytes and `s` is a valid slice.
        let r = unsafe { ffi::meshopt_decodeIndexBuffer(out.as_mut_ptr().cast(), count, size, s.as_ptr(), s.len()) };
        (r == 0).then_some(out)
    }

    pub(crate) fn encode_vertices(data: &[u8], stride: usize, version: u8, level: u8) -> Vec<u8> {
        let count = data.len() / stride;
        // SAFETY: plain size computation.
        let bound = unsafe { ffi::meshopt_encodeVertexBufferBound(count, stride) };
        let mut out = vec![0u8; bound];
        // SAFETY: `out` holds `bound` bytes and `data` holds `count * stride` bytes.
        let n =
            unsafe { ffi::meshopt_encodeVertexBufferLevel(out.as_mut_ptr(), bound, data.as_ptr().cast(), count, stride, i32::from(level), i32::from(version)) };
        out.truncate(n);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: &mut u32) -> u32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *seed >> 8
    }

    #[test]
    fn vertex_count_is_bounded_by_what_the_blocks_must_hold() {
        // One block of 256 zero vertices at stride 4: header, one control byte, the 24-byte tail.
        let mut s = vec![0xA1, 0xAA];
        s.extend_from_slice(&[0; 24]);
        assert_eq!(decode_vertices(&s, 256, 4).unwrap(), vec![0; 1024]);
        // A second block needs at least one more byte.
        let Err(crate::Error::Codec(CodecError::Stream(why))) = decode_vertices(&s, 257, 4) else { panic!("accepted") };
        assert_eq!(why, "vertex stream too short for its count");
        // Version 0: a block of 16 vertices takes a header byte for each of the stride's planes.
        let mut z = vec![0xA0];
        z.extend_from_slice(&[0; 36]);
        let Err(crate::Error::Codec(CodecError::Stream(why))) = decode_vertices(&z, 1000, 4) else { panic!("accepted") };
        assert_eq!(why, "vertex stream too short for its count");
    }

    #[test]
    fn vertices_round_trip_at_every_stride() {
        let mut s = 7;
        for stride in [4, 8, 12, 16, 20, 28, 60, 256] {
            for count in [0, 1, 15, 16, 17, 255, 300, 1000] {
                let data: Vec<u8> = (0..count * stride).map(|i| if i % 7 == 0 { lcg(&mut s) as u8 } else { (i / stride) as u8 }).collect();
                let enc = encode_vertices(&data, stride).unwrap();
                assert_eq!(enc[0], 0xA1);
                assert_eq!(decode_vertices(&enc, count, stride).unwrap(), data, "stride {stride} count {count}");
            }
        }
    }

    #[test]
    fn vertex_decoder_reads_version_1_planes_and_channels() {
        // Two 16-byte vertices: literal planes (control 3) for bytes 0..12, zero planes (control 2) for 12..16.
        let stride = 16;
        let mut s = vec![0xA1, 0xFF, 0xFF, 0xFF, 0xAA];
        for k in 0..3u8 {
            for j in 0..4u8 {
                s.extend_from_slice(&[2 * j + k, 4]);
            }
        }
        // The tail (16 + 4 bytes) is padded to 24.
        s.extend_from_slice(&[0; 4]);
        let first: Vec<u8> = (0..16).collect();
        s.extend_from_slice(&first);
        // Channels: byte deltas, 16-bit deltas, 32-bit xor rotated by 32 - 8, byte deltas.
        s.extend_from_slice(&[0, 1, 2 | (8 << 4), 0]);
        let out = decode_vertices(&s, 2, stride).unwrap();
        let v0: Vec<u8> = (0..4u8).map(|j| j.wrapping_add(unzigzag8(2 * j))).collect();
        assert_eq!(&out[0..4], &v0[..]);
        let v1: Vec<u8> = v0.iter().map(|b| b.wrapping_add(unzigzag8(4))).collect();
        assert_eq!(&out[16..20], &v1[..]);
        let p0 = u16::from_le_bytes([4, 5]).wrapping_add(unzigzag16(u16::from_le_bytes([1, 3])));
        assert_eq!(&out[4..6], &p0.to_le_bytes());
        let x = u32::from_le_bytes([8, 9, 10, 11]) ^ u32::from_le_bytes([2, 4, 6, 8]).rotate_left(24);
        assert_eq!(&out[8..12], &x.to_le_bytes());
        assert_eq!(&out[12..16], &[12, 13, 14, 15]);
        assert_eq!(&out[28..32], &[12, 13, 14, 15]);
        // The two literal bytes of the next vertex in the xor channel.
        let x1 = x ^ u32::from_le_bytes([4, 4, 4, 4]).rotate_left(24);
        assert_eq!(&out[24..28], &x1.to_le_bytes());
    }

    #[test]
    fn one_bit_groups_keep_their_first_value_in_the_low_bit() {
        // 16 vertices of 4 bytes, version 1: plane 0 under control 0 with one 1-bit group, planes 1-3 zero.
        let mut s = vec![0xA1, 0xA8, 0b01, 0x01, 0x00, 0x06];
        s.extend_from_slice(&[0; 19]);
        s.extend_from_slice(&[10, 20, 30, 40, 0]);
        let out = decode_vertices(&s, 16, 4).unwrap();
        // Only the first value is a literal (zigzag 6 = +3); the rest are zero deltas.
        let want: Vec<u8> = (0..16).flat_map(|_| [13, 20, 30, 40]).collect();
        assert_eq!(out, want);
        assert_eq!(reference::decode_vertices(&s, 16, 4).as_deref(), Some(&want[..]));
        // The encoder puts the second value (+3) in bit 1, under control 1 where code 0 is the 1-bit width.
        let mut start = want.clone();
        start[..4].copy_from_slice(&[10, 20, 30, 40]);
        let mut expect = vec![0xA1, 0xA9, 0b00, 0x02, 0x00, 0x06];
        expect.extend_from_slice(&[0; 19]);
        expect.extend_from_slice(&[10, 20, 30, 40, 0]);
        assert_eq!(encode_vertices_with(&start, 4, 1, 1).unwrap(), expect);
        assert_eq!(decode_vertices(&expect, 16, 4).unwrap(), start);
    }

    #[test]
    fn vertex_encoder_writes_the_reference_bytes() {
        let mut s = 11;
        for stride in [4, 8, 12, 16, 20, 24, 28, 32, 36, 48, 60, 64, 256] {
            for count in [0, 1, 2, 15, 16, 17, 100, 255, 256, 300, 777, 2000] {
                for shape in 0..4 {
                    let data: Vec<u8> = (0..count * stride)
                        .map(|i| {
                            let (v, b) = ((i / stride) as u32, i % stride);
                            match shape {
                                0 => lcg(&mut s) as u8,
                                1 => ((v * (b as u32 + 1)) >> (b % 3)) as u8,
                                2 => (((v / 7) as f32 * 0.37).sin().to_bits() >> (8 * (b % 4))) as u8,
                                _ => [0, 1, (v % 3) as u8, (lcg(&mut s) % 4) as u8][b % 4],
                            }
                        })
                        .collect();
                    for (version, level) in [(0, 0), (1, 0), (1, 1), (1, 2), (1, 3)] {
                        let ours = encode_vertices_with(&data, stride, version, level).unwrap();
                        let theirs = reference::encode_vertices(&data, stride, version, level);
                        assert_eq!(ours, theirs, "stride {stride} count {count} shape {shape} v{version} level {level}");
                        assert_eq!(decode_vertices(&ours, count, stride).unwrap(), data);
                    }
                }
            }
        }
    }

    #[test]
    fn vertex_decoder_refuses_a_count_the_stream_cannot_hold() {
        let enc = encode_vertices(&[1u8; 64], 4).unwrap();
        assert!(decode_vertices(&enc, 1 << 30, 4).is_err());
        assert!(decode_vertices(&enc, usize::MAX / 4, 4).is_err());
    }

    #[test]
    fn index_encoder_handles_the_largest_index() {
        const M: u32 = u32::MAX;
        let mut sets = vec![vec![0, M, M, 0, 1, 2, 6, 5, M]];
        let mut s = 5;
        for _ in 0..4000 {
            let n = 3 * (1 + lcg(&mut s) as usize % 12);
            sets.push((0..n).map(|_| [0, 1, 2, 3, 5, 6, M][lcg(&mut s) as usize % 7]).collect());
        }
        for ix in &sets {
            let data = as_bytes(ix, 4);
            let enc = encode_indices(&data, 4).unwrap();
            assert_eq!(decode_indices(&enc, ix.len(), 4).unwrap(), data, "{ix:?}");
            assert_eq!(reference::decode_indices(&enc, ix.len(), 4).as_deref(), Some(&data[..]));
        }
    }

    #[test]
    fn vertex_decoder_refuses_what_would_read_past_the_stream() {
        let data: Vec<u8> = (0..400u32).map(|i| (i * 37 % 251) as u8).collect();
        let enc = encode_vertices(&data, 20).unwrap();
        for n in 0..enc.len() {
            assert!(decode_vertices(&enc[..n], 20, 20).is_err());
        }
        // Counts in other 16-vertex groups read other amounts of data.
        assert!(decode_vertices(&enc, 100, 20).is_err());
        assert!(decode_vertices(&enc, 10, 20).is_err());
        assert!(decode_vertices(&enc, 20, 18).is_err());
        let mut v2 = enc;
        v2[0] = 0xA2;
        assert!(decode_vertices(&v2, 20, 20).is_err());
    }

    fn grid(n: u32) -> Vec<u32> {
        let mut out = Vec::new();
        for y in 0..n {
            for x in 0..n {
                let i = y * (n + 1) + x;
                out.extend_from_slice(&[i, i + 1, i + n + 1, i + 1, i + n + 2, i + n + 1]);
            }
        }
        out
    }

    fn as_bytes(ix: &[u32], size: usize) -> Vec<u8> {
        ix.iter().flat_map(|&v| if size == 2 { (v as u16).to_le_bytes().to_vec() } else { v.to_le_bytes().to_vec() }).collect()
    }

    #[test]
    fn indices_round_trip_both_sizes() {
        let mut s = 3;
        let mut sets = vec![grid(1), grid(10), grid(40), vec![0, 1, 2, 0, 1, 2, 2, 1, 0, 5, 9, 1000, 0, 1, 2]];
        sets.push((0..3000).map(|_| lcg(&mut s) % 500).collect());
        let mut strip: Vec<u32> = (0..100).flat_map(|i| [i, i + 1, i + 2]).collect();
        strip.extend((0..50).flat_map(|i| [200 - i, 201 - i, 100 + i]));
        sets.push(strip);
        for ix in &sets {
            for size in [2, 4] {
                let data = as_bytes(ix, size);
                let enc = encode_indices(&data, size).unwrap();
                assert_eq!(enc[0], 0xE1);
                assert_eq!(decode_indices(&enc, ix.len(), size).unwrap(), data);
            }
        }
        let big = as_bytes(&[70_000, 1, 3_000_000], 4);
        assert_eq!(decode_indices(&encode_indices(&big, 4).unwrap(), 3, 4).unwrap(), big);
    }

    #[test]
    fn index_decoder_reads_version_0_and_refuses_bad_streams() {
        // Version 0: triangle 0,1,2 as the fast path with table entry 0.
        let mut s = vec![0xE0, 0xF0];
        s.extend_from_slice(&CODE_AUX);
        assert_eq!(decode_indices(&s, 3, 2).unwrap(), [0, 0, 1, 0, 2, 0]);
        assert!(decode_indices(&s, 6, 2).is_err());
        assert!(decode_indices(&s, 4, 2).is_err());
        assert!(decode_indices(&s, 3, 3).is_err());
        let enc = encode_indices(&as_bytes(&grid(8), 2), 2).unwrap();
        for n in 0..enc.len() {
            let _ = decode_indices(&enc[..n], 384, 2);
        }
        let mut bad = enc.clone();
        bad[0] = 0xE2;
        assert!(decode_indices(&bad, 384, 2).is_err());
        // Bytes left before the table are refused, as the decoder's -3.
        let mut long = enc;
        long.insert(long.len() - 16, 0);
        assert!(decode_indices(&long, 384, 2).is_err());
    }
}
