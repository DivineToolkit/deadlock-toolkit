//! The old buffer layout (`MBUF`, `TBUF`), read as `meshsystem.dll` reads it (`sub_180046A70`, `sub_1800467F0`).
//!
//! Header: offset and count of the vertex buffer headers, then of the index buffer headers; each offset counts
//! from its own field. A buffer header (24 bytes): element count, element size with flags in its top 6 bits,
//! attribute offset and count, data offset and size. An attribute is 56 bytes. A zero offset is no data.

use crate::layout::{Format, VertexElement, VertexLayout};

const HEADER: usize = 16;
const BUFFER: usize = 24;
const ATTRIBUTE: usize = 56;
/// Element size bits; the rest are flags.
pub const SIZE_MASK: u32 = 0x03FF_FFFF;
/// Flag: the buffer is stored as is (the engine runs meshopt only without it).
pub const FLAG_RAW: u32 = 0x0400_0000;
/// Flag: the stored bytes are a ZSTD frame.
pub const FLAG_ZSTD: u32 = 0x0800_0000;

/// One attribute as stored: name (32 bytes), semantic index, format, offset, slot, slot type, step rate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VbibAttribute {
    pub raw: [u8; ATTRIBUTE],
}

impl VbibAttribute {
    fn u(&self, at: usize) -> u32 {
        u32::from_le_bytes([self.raw[at], self.raw[at + 1], self.raw[at + 2], self.raw[at + 3]])
    }

    /// The semantic name, up to its first NUL.
    pub fn name(&self) -> String {
        let end = self.raw[..32].iter().position(|&b| b == 0).unwrap_or(32);
        String::from_utf8_lossy(&self.raw[..end]).into_owned()
    }

    /// The engine reads one byte of it.
    pub fn semantic_index(&self) -> u32 {
        self.u(32)
    }

    pub fn format(&self) -> Format {
        Format(self.u(36))
    }

    /// The engine reads 16 bits of it.
    pub fn offset(&self) -> u32 {
        self.u(40)
    }

    pub fn slot(&self) -> u32 {
        self.u(44)
    }

    /// 0 per vertex, 1 per instance.
    pub fn slot_type(&self) -> u32 {
        self.u(48)
    }

    pub fn step_rate(&self) -> u32 {
        self.u(52)
    }
}

/// One buffer of the old layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VbibBuffer {
    pub count: u32,
    /// The size field as stored: element size in the low 26 bits, flags above.
    pub size_field: u32,
    pub attributes: Vec<VbibAttribute>,
    /// The stored bytes (compressed or not).
    pub data: Vec<u8>,
}

impl VbibBuffer {
    pub fn element_size(&self) -> u32 {
        self.size_field & SIZE_MASK
    }

    /// Whether the engine runs meshopt on it when the stored bytes are fewer than `count * size`.
    pub fn meshopt(&self) -> bool {
        self.size_field & FLAG_RAW == 0
    }

    pub fn zstd(&self) -> bool {
        self.size_field & FLAG_ZSTD != 0
    }

    /// The typed layout; `None` without attributes (index buffers).
    pub fn vertex_layout(&self) -> Option<VertexLayout> {
        if self.attributes.is_empty() {
            return None;
        }
        let elements = self
            .attributes
            .iter()
            .map(|a| VertexElement {
                semantic: a.name(),
                semantic_index: a.semantic_index(),
                format: a.format(),
                offset: a.offset(),
                slot: a.slot(),
                per_instance: a.slot_type() == 1,
                shader_semantic: None,
            })
            .collect();
        Some(VertexLayout { stride: self.element_size(), elements })
    }
}

/// An `MBUF` or `TBUF` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vbib {
    pub vertex: Vec<VbibBuffer>,
    pub index: Vec<VbibBuffer>,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

// A field's target: the field's own position plus its value; 0 is none.
fn target(b: &[u8], field: usize) -> Option<Option<usize>> {
    let v = u32_at(b, field)? as usize;
    Some(if v == 0 { None } else { Some(field.checked_add(v)?) })
}

impl Vbib {
    /// Reads the block; `Err` names what lies outside it.
    pub fn parse(b: &[u8]) -> Result<Self, &'static str> {
        let mut lists = [Vec::new(), Vec::new()];
        for (l, list) in lists.iter_mut().enumerate() {
            let count = u32_at(b, 8 * l + 4).ok_or("header outside the block")? as usize;
            if count == 0 {
                continue;
            }
            let base = target(b, 8 * l).ok_or("header outside the block")?.ok_or("buffer headers missing")?;
            if count > b.len() / BUFFER {
                return Err("more buffers than the block holds");
            }
            for k in 0..count {
                let h = base.checked_add(k * BUFFER).ok_or("buffer header outside the block")?;
                let field = |o: usize| u32_at(b, h + o).ok_or("buffer header outside the block");
                let (count, size_field, nattr, dsize) = (field(0)?, field(4)?, field(12)? as usize, field(20)? as usize);
                let mut attributes = Vec::new();
                if nattr > 0 {
                    let at = target(b, h + 8).ok_or("buffer header outside the block")?.ok_or("attributes missing")?;
                    let end = nattr.checked_mul(ATTRIBUTE).and_then(|n| n.checked_add(at)).ok_or("attributes outside the block")?;
                    let raw = b.get(at..end).ok_or("attributes outside the block")?;
                    attributes = raw.as_chunks::<ATTRIBUTE>().0.iter().map(|c| VbibAttribute { raw: *c }).collect();
                }
                let data = match target(b, h + 16).ok_or("buffer header outside the block")? {
                    Some(at) => b.get(at..at.checked_add(dsize).ok_or("data outside the block")?).ok_or("data outside the block")?.to_vec(),
                    None if dsize == 0 => Vec::new(),
                    None => return Err("data missing"),
                };
                list.push(VbibBuffer { count, size_field, attributes, data });
            }
        }
        let [vertex, index] = lists;
        Ok(Vbib { vertex, index })
    }

    /// Writes the block in the compiler's layout: header, vertex headers, index headers, then per buffer pair the
    /// vertex attributes and data and the index data, each on 4 bytes; empty sections have a zero offset.
    pub fn to_bytes(&self) -> Vec<u8> {
        let (vc, ic) = (self.vertex.len(), self.index.len());
        let mut out = vec![0u8; HEADER + BUFFER * (vc + ic)];
        let put = |out: &mut Vec<u8>, at: usize, v: u32| out[at..at + 4].copy_from_slice(&v.to_le_bytes());
        let rel = |field: usize, at: usize| (at - field) as u32;
        if vc > 0 {
            put(&mut out, 0, rel(0, HEADER));
        }
        put(&mut out, 4, vc as u32);
        if ic > 0 {
            put(&mut out, 8, rel(8, HEADER + BUFFER * vc));
        }
        put(&mut out, 12, ic as u32);
        let section = |out: &mut Vec<u8>, field: usize, bytes: &[u8]| {
            if bytes.is_empty() {
                return;
            }
            out.resize(out.len().next_multiple_of(4), 0);
            let at = out.len();
            put(out, field, rel(field, at));
            out.extend_from_slice(bytes);
        };
        for k in 0..vc.max(ic) {
            for (list, base) in [(&self.vertex, HEADER), (&self.index, HEADER + BUFFER * vc)] {
                let Some(b) = list.get(k) else { continue };
                let h = base + BUFFER * k;
                put(&mut out, h, b.count);
                put(&mut out, h + 4, b.size_field);
                put(&mut out, h + 12, b.attributes.len() as u32);
                put(&mut out, h + 20, b.data.len() as u32);
                let attrs: Vec<u8> = b.attributes.iter().flat_map(|a| a.raw).collect();
                section(&mut out, h + 8, &attrs);
                section(&mut out, h + 16, &b.data);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attr(name: &str, format: u32, offset: u32) -> VbibAttribute {
        let mut raw = [0u8; ATTRIBUTE];
        raw[..name.len()].copy_from_slice(name.as_bytes());
        raw[36..40].copy_from_slice(&format.to_le_bytes());
        raw[40..44].copy_from_slice(&offset.to_le_bytes());
        VbibAttribute { raw }
    }

    #[test]
    fn writes_and_reads_the_compiler_layout() {
        let v = VbibBuffer { count: 3, size_field: 16, attributes: vec![attr("POSITION", 6, 0), attr("TEXCOORD", 34, 12)], data: vec![7; 45] };
        let i = VbibBuffer { count: 3, size_field: 2 | FLAG_RAW, attributes: vec![], data: vec![0, 0, 1, 0, 2, 0] };
        let b = Vbib { vertex: vec![v], index: vec![i] };
        let bytes = b.to_bytes();
        // Header 16, two buffer headers, attributes at 64, data at 176, index data at 224 (4-byte aligned).
        assert_eq!(u32_at(&bytes, 40 + 16).map(|r| r + 56), Some(224));
        assert_eq!(bytes.len(), 230);
        let back = Vbib::parse(&bytes).unwrap();
        assert_eq!(back, b);
        assert_eq!(back.to_bytes(), bytes);
        let l = back.vertex[0].vertex_layout().unwrap();
        assert_eq!((l.stride, l.elements[1].semantic.as_str(), l.elements[1].format.size()), (16, "TEXCOORD", Some(4)));
        assert!(back.index[0].vertex_layout().is_none());
        assert!(!back.index[0].meshopt() && back.vertex[0].meshopt());
        for n in 0..bytes.len() {
            let _ = Vbib::parse(&bytes[..n]);
        }
        let mut huge = bytes.clone();
        huge[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Vbib::parse(&huge).is_err());
    }
}
