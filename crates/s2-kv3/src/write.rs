//! Encoding: the tree into lanes in the saver's order, then buffers, compression and header.

use std::collections::HashMap;

use crate::error::{Error, Result};
use crate::header::*;
use crate::read::MAX_DEPTH;
use crate::types::{Compression, Document, Flag, Node, Typed, Val, Version, WireType};
use crate::{lz4, zstd};

/// Overrides for [`Document::encode_with`]; `None` keeps the document's own value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EncodeOptions {
    pub version: Option<Version>,
    pub compression: Option<Compression>,
}

#[derive(Default)]
struct LaneBufs {
    b1: Vec<u8>,
    b2: Vec<u8>,
    b4: Vec<u8>,
    b8: Vec<u8>,
}

struct Writer<'a> {
    version: Version,
    types: Vec<u8>,
    objlen: Vec<u8>,
    main: LaneBufs,
    aux: LaneBufs,
    strings: Vec<&'a str>,
    ids: HashMap<&'a str, i32>,
    blobs: Vec<&'a [u8]>,
    nodes: usize,
    objects: usize,
    arrays: usize,
    main_arrays: usize,
    main_slots: usize,
    depth: usize,
}

fn fit<T: TryFrom<i128>>(v: i128, what: &'static str) -> Result<T> {
    T::try_from(v).map_err(|_| Error::FieldOverflow { what, value: v as u64 })
}

fn mismatch(ty: WireType, value: &Val) -> Error {
    let value = match value {
        Val::None => "no value",
        Val::Bool(_) => "a bool",
        Val::Int(_) => "an int",
        Val::UInt(_) => "a uint",
        Val::Float(_) => "a float",
        Val::Double(_) => "a double",
        Val::String(_) => "a string",
        Val::Blob(_) => "a blob",
        Val::Array(_) => "an array",
        Val::Typed(_) => "a typed array",
        Val::Object(_) => "an object",
    };
    Error::ValueMismatch { ty, value }
}

impl<'a> Writer<'a> {
    fn new(version: Version, table: &'a [String]) -> Result<Self> {
        let mut ids = HashMap::with_capacity(table.len());
        for (i, s) in table.iter().enumerate() {
            no_nul(s, "string table entry")?;
            ids.entry(s.as_str()).or_insert(fit(i as i128, "string count")?);
        }
        Ok(Writer {
            version,
            types: Vec::new(),
            objlen: Vec::new(),
            main: LaneBufs::default(),
            aux: LaneBufs::default(),
            strings: table.iter().map(String::as_str).collect(),
            ids,
            blobs: Vec::new(),
            nodes: 0,
            objects: 0,
            arrays: 0,
            main_arrays: 0,
            main_slots: 0,
            depth: 0,
        })
    }

    /// The saver interns by exact bytes in first-use order; the empty string is -1.
    fn string_id(&mut self, s: &'a str, what: &'static str) -> Result<i32> {
        if let Some(&id) = self.ids.get(s) {
            return Ok(id);
        }
        if s.is_empty() {
            return Ok(-1);
        }
        no_nul(s, what)?;
        let id = fit(self.strings.len() as i128, "string count")?;
        self.strings.push(s);
        self.ids.insert(s, id);
        Ok(id)
    }

    fn ty(&mut self, ty: WireType, flag: Option<Flag>) -> Result<()> {
        if self.version == Version::V4 && matches!(ty, WireType::UInt32Zero | WireType::UInt32One | WireType::ArrayTypedAux) {
            return Err(Error::NotInVersion { ty, version: 4 });
        }
        match flag {
            Some(f) if !f.allowed_on(ty) => return Err(Error::FlagOnType { flag: f, ty }),
            Some(f) => self.types.extend_from_slice(&[ty.code() | 0x80, f.code()]),
            None => self.types.push(ty.code()),
        }
        Ok(())
    }

    fn node(&mut self, n: &'a Node) -> Result<()> {
        self.nodes += 1;
        self.ty(n.ty, n.flag)?;
        self.val(n.ty, &n.value, false)
    }

    /// Header totals: plain arrays and typed arrays outside the aux rule count as main arrays.
    fn count_array(&mut self, ty: WireType, len: usize) {
        self.arrays += 1;
        if ty != WireType::ArrayTypedAux || len >= 32 {
            self.main_arrays += 1;
            self.main_slots += len.max(1);
        }
    }

    fn val(&mut self, ty: WireType, v: &'a Val, aux: bool) -> Result<()> {
        use WireType as T;
        let l = if aux { &mut self.aux } else { &mut self.main };
        match (ty, v) {
            (t, Val::None) if t.is_constant() => {}
            (T::Bool, Val::Bool(b)) => l.b1.push(*b),
            (T::Int8, Val::Int(i)) => l.b1.extend_from_slice(&fit::<i8>(i128::from(*i), "int8")?.to_le_bytes()),
            (T::UInt8, Val::UInt(u)) => l.b1.push(fit(i128::from(*u), "uint8")?),
            (T::Int16, Val::Int(i)) => l.b2.extend_from_slice(&fit::<i16>(i128::from(*i), "int16")?.to_le_bytes()),
            (T::UInt16, Val::UInt(u)) => l.b2.extend_from_slice(&fit::<u16>(i128::from(*u), "uint16")?.to_le_bytes()),
            (T::Int32, Val::Int(i)) => l.b4.extend_from_slice(&fit::<i32>(i128::from(*i), "int32")?.to_le_bytes()),
            (T::UInt32, Val::UInt(u)) => l.b4.extend_from_slice(&fit::<u32>(i128::from(*u), "uint32")?.to_le_bytes()),
            (T::Float, Val::Float(f)) => l.b4.extend_from_slice(&f.to_le_bytes()),
            (T::Int64, Val::Int(i)) => l.b8.extend_from_slice(&i.to_le_bytes()),
            (T::UInt64, Val::UInt(u)) => l.b8.extend_from_slice(&u.to_le_bytes()),
            (T::Double, Val::Double(d)) => l.b8.extend_from_slice(&d.to_le_bytes()),
            (T::String, Val::String(s)) => {
                let id = self.string_id(s, "string value")?;
                self.main.b4.extend_from_slice(&id.to_le_bytes());
            }
            (T::Blob, Val::Blob(b)) => self.blobs.push(b),
            (T::Array, Val::Array(items)) => {
                self.enter()?;
                self.count_array(ty, items.len());
                self.main.b4.extend_from_slice(&fit::<u32>(items.len() as i128, "array length")?.to_le_bytes());
                for n in items {
                    self.node(n)?;
                }
                self.depth -= 1;
            }
            (T::ArrayTyped | T::ArrayTypedByteLength | T::ArrayTypedAux, Val::Typed(t)) => {
                self.enter()?;
                self.typed(ty, t)?;
                self.depth -= 1;
            }
            (T::Object, Val::Object(members)) => {
                self.enter()?;
                self.objects += 1;
                let n = fit::<u32>(members.len() as i128, "object length")?.to_le_bytes();
                match self.version {
                    Version::V4 => self.main.b4.extend_from_slice(&n),
                    Version::V5 => self.objlen.extend_from_slice(&n),
                }
                for (name, n) in members {
                    self.nodes += 1;
                    self.ty(n.ty, n.flag)?;
                    let id = self.string_id(name, "member name")?;
                    self.main.b4.extend_from_slice(&id.to_le_bytes());
                    self.val(n.ty, &n.value, false)?;
                }
                self.depth -= 1;
            }
            (ty, v) => return Err(mismatch(ty, v)),
        }
        Ok(())
    }

    /// The reader's nesting limit, so every encoded block decodes.
    fn enter(&mut self) -> Result<()> {
        if self.depth >= MAX_DEPTH {
            return Err(Error::TooDeep(MAX_DEPTH));
        }
        self.depth += 1;
        Ok(())
    }

    fn typed(&mut self, ty: WireType, t: &'a Typed) -> Result<()> {
        if t.items.is_empty() {
            return Err(Error::EmptyTypedArray);
        }
        self.count_array(ty, t.items.len());
        match ty {
            WireType::ArrayTyped => self.main.b4.extend_from_slice(&fit::<u32>(t.items.len() as i128, "typed array length")?.to_le_bytes()),
            _ => self.main.b1.push(fit(t.items.len() as i128, "typed array length")?),
        }
        self.ty(t.elem, t.flag)?;
        for v in &t.items {
            self.val(t.elem, v, ty == WireType::ArrayTypedAux)?;
        }
        Ok(())
    }
}

/// The table stores NUL-terminated strings.
fn no_nul(s: &str, what: &'static str) -> Result<()> {
    if s.as_bytes().contains(&0) {
        return Err(Error::NulInString { what });
    }
    Ok(())
}

/// Appends `lane` at its natural alignment; zero padding.
fn push_lane(buf: &mut Vec<u8>, lane: &[u8], align: usize, always: bool) {
    if lane.is_empty() && !always {
        return;
    }
    buf.resize(buf.len().next_multiple_of(align), 0);
    buf.extend_from_slice(lane);
}

fn word(v: usize, what: &'static str) -> Result<u32> {
    fit(v as i128, what)
}

// The saver clamps these totals instead of failing.
fn clamp16(v: usize) -> u32 {
    v.min(0xFFFF) as u32
}

fn clamp31(v: usize) -> u32 {
    v.min(0x7FFF_FFFF) as u32
}

impl Document {
    /// Same version and compression as the header; byte-exact for an unchanged decoded block.
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.encode_with(EncodeOptions::default())
    }

    pub fn encode_with(&self, o: EncodeOptions) -> Result<Vec<u8>> {
        let version = o.version.unwrap_or(self.header.version);
        let compression = o.compression.unwrap_or(self.header.compression);
        let mut w = Writer::new(version, self.strings.as_slice())?;
        w.node(&self.root)?;
        let mut raw = Raw::new(version, self.header.format);
        let (method, frame) = match compression {
            Compression::None => (0, 0),
            Compression::Lz4 { frame_size } => (1, frame_size),
            Compression::Zstd => (2, 0),
        };
        raw.h[METHOD] = method;
        raw.h[DICT_FRAME] = u32::from(self.header.dict_id) | (u32::from(frame) << 16);
        raw.h[OBJECTS_ARRAYS] = clamp16(w.objects) | (clamp16(w.arrays) << 16);
        raw.h[BLOB_COUNT] = word(w.blobs.len(), "blob count")?;
        let blob_total: usize = w.blobs.iter().map(|b| b.len()).sum();
        raw.h[BLOB_TOTAL] = word(blob_total, "blob bytes")?;

        let mut table = Vec::new();
        for s in &w.strings {
            table.extend_from_slice(s.as_bytes());
            table.push(0);
        }
        let mut b4 = word(w.strings.len(), "string count")?.to_le_bytes().to_vec();
        // Buffer 1 (v5) or the only buffer (v4) up to the type stream.
        let mut buf1;
        let mut buf2 = Vec::new();
        match version {
            Version::V4 => {
                b4.extend_from_slice(&w.main.b4);
                buf1 = w.main.b1.clone();
                push_lane(&mut buf1, &w.main.b2, 2, false);
                push_lane(&mut buf1, &b4, 4, true);
                push_lane(&mut buf1, &w.main.b8, 8, true);
                buf1.extend_from_slice(&table);
                buf1.extend_from_slice(&w.types);
                raw.h[B1] = word(w.main.b1.len(), "1-byte lane")?;
                raw.h[B2] = word(w.main.b2.len() / 2, "2-byte lane")?;
                raw.h[B4] = word(b4.len() / 4, "4-byte lane")?;
                raw.h[B8] = word(w.main.b8.len() / 8, "8-byte lane")?;
                raw.h[TYPES] = word(table.len() + w.types.len(), "type stream")?;
            }
            Version::V5 => {
                b4.extend_from_slice(&w.aux.b4);
                buf1 = table;
                buf1.extend_from_slice(&w.aux.b1);
                raw.h[B1] = word(buf1.len(), "aux 1-byte lane")?;
                push_lane(&mut buf1, &w.aux.b2, 2, false);
                push_lane(&mut buf1, &b4, 4, false);
                push_lane(&mut buf1, &w.aux.b8, 8, false);
                raw.h[B2] = word(w.aux.b2.len() / 2, "aux 2-byte lane")?;
                raw.h[B4] = word(b4.len() / 4, "aux 4-byte lane")?;
                raw.h[B8] = word(w.aux.b8.len() / 8, "aux 8-byte lane")?;
                raw.h[TYPES] = word(w.types.len(), "type stream")?;
                buf2 = std::mem::take(&mut w.objlen);
                buf2.extend_from_slice(&w.main.b1);
                push_lane(&mut buf2, &w.main.b2, 2, false);
                push_lane(&mut buf2, &w.main.b4, 4, false);
                push_lane(&mut buf2, &w.main.b8, 8, false);
                buf2.extend_from_slice(&w.types);
                raw.h[MAIN_B1] = word(w.main.b1.len(), "1-byte lane")?;
                raw.h[MAIN_B2] = word(w.main.b2.len() / 2, "2-byte lane")?;
                raw.h[MAIN_B4] = word(w.main.b4.len() / 4, "4-byte lane")?;
                raw.h[MAIN_B8] = word(w.main.b8.len() / 8, "8-byte lane")?;
                raw.h[NODES] = clamp31(w.nodes);
                raw.h[OBJECTS] = clamp31(w.objects);
                raw.h[MAIN_ARRAYS] = clamp31(w.main_arrays);
                raw.h[MAIN_SLOTS] = clamp31(w.main_slots);
            }
        }
        let last = if version == Version::V4 { &mut buf1 } else { &mut buf2 };
        for b in &w.blobs {
            last.extend_from_slice(&word(b.len(), "blob size")?.to_le_bytes());
        }
        last.extend_from_slice(&TRAILER.to_le_bytes());

        // Blob data after the buffers; LZ4 also appends its chunk sizes to the last buffer.
        let mut blob_data = Vec::new();
        let mut blob_frame = Vec::new();
        if !w.blobs.is_empty() {
            match compression {
                Compression::None => w.blobs.iter().for_each(|b| blob_data.extend_from_slice(b)),
                Compression::Lz4 { frame_size } => {
                    let mut chunks = lz4::ChunkWriter::new(usize::from(frame_size))?;
                    let mut sizes = Vec::new();
                    for b in &w.blobs {
                        chunks.blob(b, &mut sizes, &mut blob_data)?;
                    }
                    raw.h[CHUNK_LIST] = if version == Version::V5 { word(sizes.len(), "chunk list")? } else { 0 };
                    last.extend_from_slice(&sizes);
                }
                Compression::Zstd => {}
            }
        }
        let unc = buf1.len() + buf2.len();
        raw.h[UNC_TOTAL] = word(unc, "buffer bytes")?;
        if version == Version::V5 {
            raw.h[UNC1] = word(buf1.len(), "buffer 1")?;
            raw.h[UNC2] = word(buf2.len(), "buffer 2")?;
        }
        let (c1, c2) = match compression {
            Compression::None => (buf1, buf2),
            Compression::Lz4 { .. } => (lz4::compress(&buf1)?, if version == Version::V5 { lz4::compress(&buf2)? } else { Vec::new() }),
            Compression::Zstd => {
                let mut enc = zstd::Encoder::new(unc + blob_total)?;
                let c1 = enc.buffer(&buf1)?;
                let c2 = if version == Version::V5 { enc.buffer(&buf2)? } else { Vec::new() };
                if !w.blobs.is_empty() {
                    blob_frame = enc.blobs(&w.blobs)?;
                }
                (c1, c2)
            }
        };
        let comp = match compression {
            Compression::None => unc,
            Compression::Lz4 { .. } => c1.len() + c2.len(),
            Compression::Zstd => c1.len() + c2.len() + blob_frame.len(),
        };
        raw.h[COMP_TOTAL] = word(comp, "compressed bytes")?;
        if version == Version::V5 && compression != Compression::None {
            raw.h[COMP1] = word(c1.len(), "buffer 1")?;
            raw.h[COMP2] = word(c2.len(), "buffer 2")?;
        }
        let mut out = Vec::with_capacity(Raw::len(version).saturating_add(comp).saturating_add(blob_data.len()).saturating_add(4));
        raw.write(&mut out);
        out.extend_from_slice(&c1);
        out.extend_from_slice(&c2);
        out.extend_from_slice(&blob_frame);
        out.extend_from_slice(&blob_data);
        if !w.blobs.is_empty() {
            out.extend_from_slice(&TRAILER.to_le_bytes());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Guid, Header};

    fn doc(version: Version, compression: Compression, root: Node) -> Document {
        Document::new(Header { version, format: Guid::GENERIC, compression, dict_id: 0 }, root)
    }

    fn small() -> Node {
        Node::new(
            WireType::Object,
            Val::Object(vec![
                ("a".into(), Node::new(WireType::Int32, Val::Int(7))),
                ("b".into(), Node { ty: WireType::String, flag: Some(Flag::Resource), value: Val::String("x".into()) }),
                (
                    "c".into(),
                    Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Double, flag: None, items: vec![Val::Double(0.5)] })),
                ),
            ]),
        )
    }

    fn block(magic: u8, words: &[u32], body: &[u8]) -> Vec<u8> {
        let mut out = vec![magic, 0x33, 0x56, 0x4B];
        out.extend_from_slice(&Guid::GENERIC.0);
        words.iter().for_each(|w| out.extend_from_slice(&w.to_le_bytes()));
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn v5_uncompressed_layout() {
        let words = [0, 0, 8, 1, 0, 6, 0x1_0001, 62, 62, 0, 0, 0, 0, 12, 0, 50, 0, 1, 0, 5, 1, 4, 1, 1, 1];
        #[rustfmt::skip]
        let body = [
            // Buffer 1: strings, then the string count in the 4-byte lane.
            b'a', 0, b'b', 0, b'x', 0, b'c', 0, 4, 0, 0, 0,
            // Buffer 2: object length, typed count, padding, ids and int32, padding, double, types, trailer.
            3, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0xE0, 0x3F, 9, 11, 0x86, 1, 24, 5, 0x00, 0xDD, 0xEE, 0xFF,
        ];
        assert_eq!(doc(Version::V5, Compression::None, small()).encode().unwrap(), block(5, &words, &body));
    }

    #[test]
    fn v4_uncompressed_layout() {
        let words = [0, 0, 1, 7, 1, 14, 0x1_0001, 58, 58, 0, 0, 0, 0];
        #[rustfmt::skip]
        let body = [
            // 1-byte lane, padding, string count and 4-byte lane, 8-byte lane, strings, types, trailer.
            1, 0, 0, 0, 4, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0xE0, 0x3F, b'a', 0, b'b', 0, b'x', 0, b'c', 0, 9, 11, 0x86, 1, 24, 5,
            0x00, 0xDD, 0xEE, 0xFF,
        ];
        assert_eq!(doc(Version::V4, Compression::None, small()).encode().unwrap(), block(4, &words, &body));
    }

    /// Encodes to exactly `bytes` and decodes back to the same tree.
    fn both_ways(d: &Document, bytes: &[u8]) {
        assert_eq!(d.encode().unwrap(), bytes);
        assert_eq!(crate::read::decode(bytes).unwrap().root, d.root);
    }

    #[test]
    fn v5_packed_array_in_the_aux_lanes() {
        let items = vec![Val::Int(7), Val::Int(9)];
        let root = Node::new(
            WireType::Object,
            Val::Object(vec![("a".into(), Node::new(WireType::ArrayTypedAux, Val::Typed(Typed { elem: WireType::Int32, flag: None, items })))]),
        );
        let words = [0, 0, 2, 3, 0, 3, 0x1_0001, 35, 35, 0, 0, 0, 0, 16, 0, 19, 0, 1, 0, 1, 0, 2, 1, 0, 0];
        #[rustfmt::skip]
        let body = [
            // Buffer 1: strings, padding, then string count and both items in the aux 4-byte lane.
            b'a', 0, 0, 0, 1, 0, 0, 0, 7, 0, 0, 0, 9, 0, 0, 0,
            // Buffer 2: object length, item count, padding, member name id, types, trailer.
            1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 9, 25, 11, 0x00, 0xDD, 0xEE, 0xFF,
        ];
        both_ways(&doc(Version::V5, Compression::None, root), &block(5, &words, &body));
    }

    #[test]
    fn v5_blob_after_the_buffers() {
        let root = Node::new(WireType::Blob, Val::Blob(vec![0xAA, 0xBB, 0xCC]));
        let words = [0, 0, 0, 1, 0, 1, 0, 13, 13, 1, 3, 0, 0, 4, 0, 9, 0, 0, 0, 0, 0, 1, 0, 0, 0];
        #[rustfmt::skip]
        let body = [
            // Buffer 1: the string count; buffer 2: type, blob size, trailer.
            0, 0, 0, 0, 7, 3, 0, 0, 0, 0x00, 0xDD, 0xEE, 0xFF,
            // The blob, then the end trailer.
            0xAA, 0xBB, 0xCC, 0x00, 0xDD, 0xEE, 0xFF,
        ];
        both_ways(&doc(Version::V5, Compression::None, root), &block(5, &words, &body));
    }

    #[test]
    fn v5_lz4_blob_with_its_chunk_list() {
        let root = Node::new(WireType::Blob, Val::Blob(vec![1, 2, 3, 4, 5]));
        let words = [1, 16384 << 16, 0, 1, 0, 1, 0, 15, 17, 1, 5, 0, 2, 4, 5, 11, 12, 0, 0, 0, 0, 1, 0, 0, 0];
        #[rustfmt::skip]
        let body = [
            // Buffer 1 and buffer 2 as single LZ4 literal runs (token = length << 4).
            0x40, 0, 0, 0, 0,
            0xB0, 7, 5, 0, 0, 0, 0x00, 0xDD, 0xEE, 0xFF, 6, 0,
            // The one blob chunk (6 bytes, as the list says), then the end trailer.
            0x50, 1, 2, 3, 4, 5, 0x00, 0xDD, 0xEE, 0xFF,
        ];
        both_ways(&doc(Version::V5, Compression::Lz4 { frame_size: 16384 }, root), &block(5, &words, &body));
    }

    #[test]
    fn lz4_blobs_are_chunked_and_listed() {
        let root = Node::new(
            WireType::Array,
            Val::Array(vec![Node::new(WireType::Blob, Val::Blob(vec![9; 40000])), Node::new(WireType::Blob, Val::Blob(vec![1; 3]))]),
        );
        let out = doc(Version::V5, Compression::Lz4 { frame_size: 16384 }, root).encode().unwrap();
        let word = |i: usize| u32::from_le_bytes(out[20 + 4 * i..24 + 4 * i].try_into().unwrap());
        // Three chunks for the first blob, one for the second: four u16 sizes.
        assert_eq!((word(METHOD), word(DICT_FRAME), word(BLOB_COUNT), word(BLOB_TOTAL), word(CHUNK_LIST)), (1, 16384 << 16, 2, 40003, 8));
        assert_eq!(out[out.len() - 4..], TRAILER.to_le_bytes());
    }

    #[test]
    fn invalid_trees_are_refused() {
        let empty = Node::new(WireType::ArrayTyped, Val::Typed(Typed { elem: WireType::Int32, flag: None, items: Vec::new() }));
        assert!(matches!(doc(Version::V5, Compression::None, empty).encode(), Err(Error::EmptyTypedArray)));
        let wrong = Node::new(WireType::Int32, Val::Double(1.0));
        assert!(matches!(doc(Version::V5, Compression::None, wrong).encode(), Err(Error::ValueMismatch { ty: WireType::Int32, value: "a double" })));
        let big = Node::new(WireType::Int8, Val::Int(300));
        assert!(matches!(doc(Version::V5, Compression::None, big).encode(), Err(Error::FieldOverflow { what: "int8", value: 300 })));
        let flagged = Node { ty: WireType::Int32, flag: Some(Flag::Resource), value: Val::Int(1) };
        assert!(matches!(doc(Version::V5, Compression::None, flagged).encode(), Err(Error::FlagOnType { .. })));
        let v5_only = Node::new(WireType::UInt32One, Val::None);
        assert!(matches!(doc(Version::V4, Compression::None, v5_only).encode(), Err(Error::NotInVersion { ty: WireType::UInt32One, version: 4 })));
        let no_frame = Node::new(WireType::Blob, Val::Blob(vec![1]));
        assert!(doc(Version::V5, Compression::Lz4 { frame_size: 0 }, no_frame).encode().is_err());
    }
}
