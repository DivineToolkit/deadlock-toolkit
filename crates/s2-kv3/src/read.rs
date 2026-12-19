//! Decoding: header checks, buffers, lanes and blobs, then the node tree.

use crate::budget::{self, Budget};
use crate::error::{Error, Result};
use crate::header::*;
use crate::types::{Compression, Document, Flag, Guid, Header, Node, Strings, Typed, Val, Version, WireType};
use crate::{lz4, zstd};

/// Containers nested deeper than this are rejected by decode and encode; game files reach 34.
pub const MAX_DEPTH: usize = 64;
// LZ4 cannot expand one input byte into more than 255 output bytes.
const LZ4_RATIO: u64 = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Codec {
    None,
    Lz4,
    Zstd,
}

impl Codec {
    /// The loader tests bit 0, then bit 1; anything else reads as uncompressed.
    pub(crate) fn of(method: u32) -> Codec {
        if method & 1 != 0 {
            Codec::Lz4
        } else if method & 2 != 0 {
            Codec::Zstd
        } else {
            Codec::None
        }
    }
}

/// The bytes after the header, read front to back.
struct Input<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Input<'a> {
    fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.data.len()).ok_or(Error::OutOfRange { what })?;
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn rest(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }
}

/// One lane: values of one width, read in order.
#[derive(Clone, Copy)]
pub(crate) struct Lane<'a> {
    data: &'a [u8],
    what: &'static str,
}

impl<'a> Lane<'a> {
    fn new(data: &'a [u8], what: &'static str) -> Self {
        Lane { data, what }
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (a, rest) = self.data.split_first_chunk::<N>().ok_or(Error::OutOfRange { what: self.what })?;
        self.data = rest;
        Ok(*a)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take::<1>()?[0])
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take()?))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Lanes<'a> {
    b1: Lane<'a>,
    b2: Lane<'a>,
    b4: Lane<'a>,
    b8: Lane<'a>,
}

fn align(at: usize, to: usize) -> Result<usize> {
    at.checked_next_multiple_of(to).ok_or(Error::OutOfRange { what: "lane alignment" })
}

/// Lays out the four lanes from `at`: bytes of the 1-byte lane, then counts of 2, 4 and 8-byte values.
fn lanes<'a>(buf: &'a [u8], at: usize, counts: [usize; 4], align_empty: bool, names: [&'static str; 4]) -> Result<(Lanes<'a>, usize)> {
    let mut at = at;
    let mut out = [Lane::new(&[], names[0]); 4];
    for (i, (&count, width)) in counts.iter().zip([1usize, 2, 4, 8]).enumerate() {
        if count > 0 || align_empty {
            at = align(at, width)?;
        }
        let len = count.checked_mul(width).ok_or(Error::OutOfRange { what: names[i] })?;
        let end = at.checked_add(len).filter(|&e| e <= buf.len()).ok_or(Error::OutOfRange { what: names[i] })?;
        out[i] = Lane::new(&buf[at..end], names[i]);
        at = end;
    }
    let [b1, b2, b4, b8] = out;
    Ok((Lanes { b1, b2, b4, b8 }, at))
}

/// Where everything sits inside the decompressed buffers.
struct Layout<'a> {
    main: Lanes<'a>,
    aux: Lanes<'a>,
    objlen: Lane<'a>,
    // v5: the strings lead the aux 1-byte lane; v4: they lead the type region.
    strings: &'a [u8],
    types: &'a [u8],
    // Blob sizes, trailer and LZ4 chunk sizes after the type stream.
    tail: &'a [u8],
}

fn slice<'a>(buf: &'a [u8], at: usize, len: usize, what: &'static str) -> Result<&'a [u8]> {
    at.checked_add(len).and_then(|end| buf.get(at..end)).ok_or(Error::OutOfRange { what })
}

fn layout<'a>(raw: &Raw, buf1: &'a [u8], buf2: &'a [u8]) -> Result<Layout<'a>> {
    let empty = Lanes { b1: Lane::new(&[], "aux"), b2: Lane::new(&[], "aux"), b4: Lane::new(&[], "aux"), b8: Lane::new(&[], "aux") };
    match raw.version {
        Version::V4 => {
            let counts = [raw.get(B1), raw.get(B2), raw.get(B4), raw.get(B8)];
            let (main, end) = lanes(buf1, 0, counts, true, ["1-byte lane", "2-byte lane", "4-byte lane", "8-byte lane"])?;
            let region = slice(buf1, end, raw.get(TYPES), "type stream")?;
            let tail = &buf1[end + region.len()..];
            Ok(Layout { main, aux: empty, objlen: Lane::new(&[], "object lengths"), strings: region, types: region, tail })
        }
        Version::V5 => {
            let counts = [raw.get(B1), raw.get(B2), raw.get(B4), raw.get(B8)];
            let (aux, end) = lanes(buf1, 0, counts, false, ["aux 1-byte lane", "aux 2-byte lane", "aux 4-byte lane", "aux 8-byte lane"])?;
            if end != buf1.len() {
                return Err(Error::Layout { what: "buffer 1 lanes", got: end as u64, want: buf1.len() as u64 });
            }
            let objects = raw.get(OBJECTS).checked_mul(4).ok_or(Error::OutOfRange { what: "object lengths" })?;
            let objlen = Lane::new(slice(buf2, 0, objects, "object lengths")?, "object lengths");
            let counts = [raw.get(MAIN_B1), raw.get(MAIN_B2), raw.get(MAIN_B4), raw.get(MAIN_B8)];
            let (main, end) = lanes(buf2, objects, counts, false, ["1-byte lane", "2-byte lane", "4-byte lane", "8-byte lane"])?;
            let types = slice(buf2, end, raw.get(TYPES), "type stream")?;
            let types_end = end + types.len();
            let tail_len = raw.get(BLOB_COUNT).checked_mul(4).and_then(|n| n.checked_add(4)).and_then(|n| n.checked_add(raw.get(CHUNK_LIST)));
            if tail_len.and_then(|t| types_end.checked_add(t)) != Some(buf2.len()) {
                return Err(Error::Layout { what: "buffer 2 type stream", got: types_end as u64, want: buf2.len() as u64 });
            }
            let strings = aux.b1.data;
            Ok(Layout { main, aux, objlen, strings, types, tail: &buf2[types_end..] })
        }
    }
}

/// Reads `count` NUL-terminated strings from the front of `src`; returns them and the bytes used.
fn strings(src: &[u8], count: usize, budget: &mut Budget) -> Result<(Vec<String>, usize)> {
    if count > src.len() {
        return Err(Error::TooLarge { what: "string count", value: count as u64, limit: src.len() as u64 });
    }
    budget.items::<String>(count)?;
    let mut out = budget::vec_for(count, "string table")?;
    let mut at = 0;
    for i in 0..count {
        let len = src[at..].iter().position(|&b| b == 0).ok_or(Error::OutOfRange { what: "string table" })?;
        let s = std::str::from_utf8(&src[at..at + len]).map_err(|_| Error::NotUtf8(i))?;
        budget.charge(len as u64)?;
        out.push(budget::string(s, "string table")?);
        at += len + 1;
    }
    Ok((out, at))
}

/// A block with its buffers decompressed and its blobs split out.
pub(crate) struct Unpacked {
    pub(crate) raw: Raw,
    pub(crate) buf1: Vec<u8>,
    pub(crate) buf2: Vec<u8>,
    pub(crate) blobs: Vec<Vec<u8>>,
    // Bytes of LZ4 chunk sizes at the end of the buffer that holds the types.
    pub(crate) list_len: usize,
}

fn buffer(input: &mut Input<'_>, codec: Codec, unc: usize, comp: usize, what: &'static str, budget: &mut Budget) -> Result<Vec<u8>> {
    match codec {
        Codec::None => {
            let src = input.take(unc, what)?;
            budget.charge(unc as u64)?;
            budget::copy(src, what)
        }
        Codec::Lz4 => {
            let limit = (comp as u64).saturating_mul(LZ4_RATIO).saturating_add(64);
            if unc as u64 > limit {
                return Err(Error::TooLarge { what, value: unc as u64, limit });
            }
            let src = input.take(comp, what)?;
            budget.charge(unc as u64)?;
            lz4::decompress(src, unc, what)
        }
        Codec::Zstd => {
            let n = zstd::frame_len(input.rest(), what)?;
            if n > comp {
                return Err(Error::Layout { what, got: n as u64, want: comp as u64 });
            }
            let src = input.take(n, what)?;
            budget.charge(unc as u64)?;
            zstd::decompress(src, unc, what)
        }
    }
}

pub(crate) fn unpack(block: &[u8], budget: &mut Budget) -> Result<Unpacked> {
    let raw = Raw::parse(block)?;
    let body = &block[Raw::len(raw.version)..];
    if raw.get(COMP_TOTAL) > body.len() {
        return Err(Error::Truncated { len: block.len(), need: Raw::len(raw.version).saturating_add(raw.get(COMP_TOTAL)) });
    }
    let codec = Codec::of(raw.h[METHOD]);
    let mut input = Input { data: body, pos: 0 };
    let (buf1, buf2) = match raw.version {
        Version::V4 => (buffer(&mut input, codec, raw.get(UNC_TOTAL), raw.get(COMP_TOTAL), "buffer", budget)?, Vec::new()),
        Version::V5 => {
            let b1 = buffer(&mut input, codec, raw.get(UNC1), raw.get(COMP1), "buffer 1", budget)?;
            let b2 = buffer(&mut input, codec, raw.get(UNC2), raw.get(COMP2), "buffer 2", budget)?;
            (b1, b2)
        }
    };
    let lay = layout(&raw, &buf1, &buf2)?;
    let mut tail = Lane::new(lay.tail, "blob sizes");
    let count = raw.get(BLOB_COUNT);
    // Every size is read from the tail, so the tail bounds the count.
    let slots = count.min(lay.tail.len() / 4);
    budget.items::<usize>(slots)?;
    let mut sizes = budget::vec_for(slots, "blob sizes")?;
    let mut sum = 0u64;
    for _ in 0..count {
        let n = tail.u32()?;
        sum = sum.saturating_add(u64::from(n));
        sizes.push(n as usize);
    }
    if sum != u64::from(raw.h[BLOB_TOTAL]) {
        return Err(Error::BlobTotal { sum, total: u64::from(raw.h[BLOB_TOTAL]) });
    }
    if tail.u32().map_err(|_| Error::MissingTrailer { at: "after the type stream" })? != TRAILER {
        return Err(Error::MissingTrailer { at: "after the type stream" });
    }
    let list = tail.data;
    let list_len = list.len();
    let blobs = if count == 0 { Vec::new() } else { blobs(&mut input, codec, &sizes, sum, list, raw.frame(), budget)? };
    if count > 0 && input.take(4, "end trailer").ok() != Some(&TRAILER.to_le_bytes()[..]) {
        return Err(Error::MissingTrailer { at: "after the blobs" });
    }
    Ok(Unpacked { raw, buf1, buf2, blobs, list_len })
}

fn blobs(input: &mut Input<'_>, codec: Codec, sizes: &[usize], total: u64, list: &[u8], frame: u16, budget: &mut Budget) -> Result<Vec<Vec<u8>>> {
    let total = usize::try_from(total).map_err(|_| Error::TooLarge { what: "blob bytes", value: total, limit: usize::MAX as u64 })?;
    budget.items::<Vec<u8>>(sizes.len())?;
    let mut out = budget::vec_for(sizes.len(), "blobs")?;
    if codec == Codec::None {
        let all = input.take(total, "blob data")?;
        split(all, sizes, &mut out, budget)?;
        return Ok(out);
    }
    // The whole blob stream is decoded first, then split; both are charged.
    budget.charge(total as u64)?;
    let all = match codec {
        Codec::Zstd => {
            let n = zstd::frame_len(input.rest(), "blob frame")?;
            zstd::decompress(input.take(n, "blob frame")?, total, "blob frame")?
        }
        _ => {
            let frame = usize::from(frame);
            let limit = (list.len() / 2) as u64 * frame as u64;
            if total as u64 > limit {
                return Err(Error::TooLarge { what: "blob bytes", value: total as u64, limit });
            }
            let mut chunks = Lane::new(list, "blob chunk sizes");
            let mut all = Vec::new();
            for &size in sizes {
                let end = all.len().checked_add(size).ok_or(Error::OutOfRange { what: "blob data" })?;
                while all.len() < end {
                    let n = u16::from_le_bytes(chunks.take()?);
                    let src = input.take(usize::from(n), "blob chunk")?;
                    let max = frame.min(end - all.len());
                    budget::grow(&mut all, max, total, "blob data")?;
                    lz4::decompress_chunk(src, &mut all, max)?;
                }
            }
            all
        }
    };
    split(&all, sizes, &mut out, budget)?;
    Ok(out)
}

fn split(all: &[u8], sizes: &[usize], out: &mut Vec<Vec<u8>>, budget: &mut Budget) -> Result<()> {
    let mut at = 0usize;
    for &n in sizes {
        let b = at.checked_add(n).and_then(|end| all.get(at..end)).ok_or(Error::OutOfRange { what: "blob data" })?;
        budget.charge(n as u64)?;
        out.push(budget::copy(b, "blob")?);
        at += n;
    }
    Ok(())
}

/// Walks the type stream and lanes in the loader's order.
struct Tree<'a> {
    version: Version,
    types: Lane<'a>,
    objlen: Lane<'a>,
    main: Lanes<'a>,
    aux: Lanes<'a>,
    strings: &'a [String],
    blobs: std::vec::IntoIter<Vec<u8>>,
    blob_count: usize,
    budget: &'a mut Budget,
    keep_empty_typed: bool,
}

impl Tree<'_> {
    fn ty(&mut self) -> Result<(WireType, Option<Flag>)> {
        let b = self.types.u8()?;
        let flag = if b & 0x80 != 0 {
            let f = self.types.u8()?;
            Some(Flag::from_code(f).ok_or(Error::BadFlag(f))?)
        } else {
            None
        };
        // The loader skips one byte after a type with bit 0x40; no shipped file sets it.
        if b & 0x40 != 0 {
            self.types.u8()?;
        }
        let ty = WireType::from_code(b & 0x3F).ok_or(Error::UnknownType(b & 0x3F))?;
        if let Some(flag) = flag {
            if !flag.allowed_on(ty) {
                return Err(Error::FlagOnType { flag, ty });
            }
        }
        if matches!(ty, WireType::UInt32Zero | WireType::UInt32One) && self.version == Version::V4 {
            return Err(Error::TypeNeedsVersion { ty, need: 5 });
        }
        Ok((ty, flag))
    }

    /// Every node owns a copy of its table entry; each copy is charged.
    fn string(&mut self, id: i32) -> Result<String> {
        // The loader reads -1 and ids past the table as the empty string.
        let s = usize::try_from(id).ok().and_then(|i| self.strings.get(i)).map_or("", String::as_str);
        self.budget.charge(s.len() as u64)?;
        budget::string(s, "string")
    }

    fn node(&mut self, depth: usize) -> Result<Node> {
        let (ty, flag) = self.ty()?;
        let value = self.val(ty, false, depth)?;
        Ok(Node { ty, flag, value })
    }

    /// `aux`: direct scalar items of a type 25 array come from the aux lanes.
    fn val(&mut self, ty: WireType, aux: bool, depth: usize) -> Result<Val> {
        use WireType as T;
        let l = if aux { &mut self.aux } else { &mut self.main };
        Ok(match ty {
            T::Null | T::True | T::False | T::Int64Zero | T::Int64One | T::DoubleZero | T::DoubleOne | T::UInt32Zero | T::UInt32One => Val::None,
            T::Bool => Val::Bool(l.b1.u8()?),
            T::Int8 => Val::Int(i64::from(l.b1.u8()? as i8)),
            T::UInt8 => Val::UInt(u64::from(l.b1.u8()?)),
            T::Int16 => Val::Int(i64::from(i16::from_le_bytes(l.b2.take()?))),
            T::UInt16 => Val::UInt(u64::from(u16::from_le_bytes(l.b2.take()?))),
            T::Int32 => Val::Int(i64::from(i32::from_le_bytes(l.b4.take()?))),
            T::UInt32 => Val::UInt(u64::from(u32::from_le_bytes(l.b4.take()?))),
            T::Float => Val::Float(f32::from_le_bytes(l.b4.take()?)),
            T::Int64 => Val::Int(i64::from_le_bytes(l.b8.take()?)),
            T::UInt64 => Val::UInt(u64::from_le_bytes(l.b8.take()?)),
            T::Double => Val::Double(f64::from_le_bytes(l.b8.take()?)),
            T::String => {
                let id = i32::from_le_bytes(self.main.b4.take()?);
                Val::String(self.string(id)?)
            }
            T::Blob => Val::Blob(self.blobs.next().ok_or(Error::BlobCount(self.blob_count))?),
            T::Array => {
                let n = self.main.b4.u32()? as usize;
                let depth = deeper(depth)?;
                self.budget.items::<Node>(n)?;
                let mut items = budget::vec_for(n, "array")?;
                for _ in 0..n {
                    items.push(self.node(depth)?);
                }
                Val::Array(items)
            }
            T::Object => {
                let n = match self.version {
                    Version::V4 => self.main.b4.u32()?,
                    Version::V5 => self.objlen.u32()?,
                } as usize;
                let depth = deeper(depth)?;
                self.budget.items::<(String, Node)>(n)?;
                let mut members = budget::vec_for(n, "object")?;
                for _ in 0..n {
                    let (ty, flag) = self.ty()?;
                    let id = i32::from_le_bytes(self.main.b4.take()?);
                    let name = self.string(id)?;
                    let value = self.val(ty, false, depth)?;
                    members.push((name, Node { ty, flag, value }));
                }
                Val::Object(members)
            }
            T::ArrayTyped | T::ArrayTypedByteLength | T::ArrayTypedAux => {
                let n = if ty == T::ArrayTyped { self.main.b4.u32()? as usize } else { usize::from(self.main.b1.u8()?) };
                if n == 0 && !self.keep_empty_typed {
                    return Err(Error::EmptyTypedArray);
                }
                let depth = deeper(depth)?;
                let (elem, flag) = self.ty()?;
                self.budget.items::<Val>(n)?;
                let mut items = budget::vec_for(n, "typed array")?;
                for _ in 0..n {
                    items.push(self.val(elem, ty == T::ArrayTypedAux, depth)?);
                }
                Val::Typed(Typed { elem, flag, items })
            }
        })
    }
}

fn deeper(depth: usize) -> Result<usize> {
    if depth >= MAX_DEPTH {
        return Err(Error::TooDeep(MAX_DEPTH));
    }
    Ok(depth + 1)
}

pub(crate) fn header_of(raw: &Raw) -> Header {
    let compression = match Codec::of(raw.h[METHOD]) {
        Codec::None => Compression::None,
        Codec::Lz4 => Compression::Lz4 { frame_size: raw.frame() },
        Codec::Zstd => Compression::Zstd,
    };
    Header { version: raw.version, format: raw.format, compression, dict_id: raw.dict() }
}

/// Limits for one [`decode_with`] or [`payload_with`] call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DecodeOptions {
    /// The most heap bytes this call may use; `None` keeps the default of 4096 per input byte plus 1 MiB, at most [`crate::DEFAULT_MAX_HEAP`].
    pub max_heap_bytes: Option<u64>,
    /// Read a typed array with no items, which the game refuses, so that [`Document::normalize`] can repair it.
    pub keep_empty_typed: bool,
}

/// [`decode`] with the caller's options; going over the heap limit is `Error::TooLarge` carrying that limit.
pub fn decode_with(block: &[u8], options: DecodeOptions) -> Result<Document> {
    decode_opts(block, &mut Budget::for_options(block.len(), options.max_heap_bytes), options.keep_empty_typed)
}

/// [`payload`] with the caller's heap limit.
pub fn payload_with(block: &[u8], options: DecodeOptions) -> Result<Payload> {
    payload_in(block, &mut Budget::for_options(block.len(), options.max_heap_bytes))
}

/// Decodes a binary KV3 block (v4 or v5, any compression) without losing wire detail.
pub fn decode(block: &[u8]) -> Result<Document> {
    decode_in(block, &mut Budget::for_block(block.len()))
}

/// [`decode`] against a given budget, which holds what was charged afterwards.
pub(crate) fn decode_in(block: &[u8], budget: &mut Budget) -> Result<Document> {
    decode_opts(block, budget, false)
}

pub(crate) fn decode_opts(block: &[u8], budget: &mut Budget, keep_empty_typed: bool) -> Result<Document> {
    let u = unpack(block, budget)?;
    let lay = layout(&u.raw, &u.buf1, &u.buf2)?;
    let mut count_lane = match u.raw.version {
        Version::V4 => lay.main.b4,
        Version::V5 => lay.aux.b4,
    };
    let count = count_lane.u32()? as usize;
    let (table, used) = strings(lay.strings, count, budget)?;
    let (mut main, mut aux, types) = (lay.main, lay.aux, lay.types);
    let types = match u.raw.version {
        Version::V4 => {
            main.b4 = count_lane;
            &types[used..]
        }
        Version::V5 => {
            aux.b4 = count_lane;
            aux.b1.data = &aux.b1.data[used..];
            types
        }
    };
    let blob_count = u.blobs.len();
    let mut tree = Tree {
        version: u.raw.version,
        types: Lane::new(types, "type stream"),
        objlen: lay.objlen,
        main,
        aux,
        strings: &table,
        blobs: u.blobs.into_iter(),
        blob_count,
        budget,
        keep_empty_typed,
    };
    tree.budget.items::<Node>(1)?;
    let root = tree.node(0)?;
    Ok(Document { header: header_of(&u.raw), strings: Strings::from(table), root })
}

/// The compressor-independent part of a block: header counts and decompressed bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    pub version: Version,
    pub format: Guid,
    /// Header dwords, with those that depend on the compressor set to 0.
    pub counts: Vec<u32>,
    /// Decompressed buffers without the LZ4 chunk-size list.
    pub buffers: Vec<Vec<u8>>,
    pub blobs: Vec<Vec<u8>>,
}

/// Decompresses a block for comparing two encodings of the same tree.
pub fn payload(block: &[u8]) -> Result<Payload> {
    payload_in(block, &mut Budget::for_block(block.len()))
}

fn payload_in(block: &[u8], budget: &mut Budget) -> Result<Payload> {
    let mut u = unpack(block, budget)?;
    let mut counts = u.raw.h[..Raw::words(u.raw.version)].to_vec();
    for i in [METHOD, DICT_FRAME, UNC_TOTAL, COMP_TOTAL, CHUNK_LIST, UNC2, COMP1, COMP2] {
        if let Some(c) = counts.get_mut(i) {
            *c = 0;
        }
    }
    let last = if u.raw.version == Version::V4 { &mut u.buf1 } else { &mut u.buf2 };
    last.truncate(last.len() - u.list_len);
    let buffers = match u.raw.version {
        Version::V4 => vec![u.buf1],
        Version::V5 => vec![u.buf1, u.buf2],
    };
    Ok(Payload { version: u.raw.version, format: u.raw.format, counts, buffers, blobs: u.blobs })
}
