//! The resource around a `DATA` document, and typed reads of its leaves.

use s2_kv3::{DecodeOptions, Document, Header, Node, NodeRef, Path, Val, WireType};
use s2_resource::{FourCC, Resource, ResourceBuf};

use crate::transform::Transform;
use crate::{Error, Result};

/// Memory bounds for reading; build with [`Limits::new`] or `Limits::default()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// Heap one file's KV3 blocks, and the values read out of them, may use together. A block never gets more than
    /// 4096 bytes per byte of it plus 1 MiB, whatever this says. The poses [`crate::Clip::frames`] returns may not
    /// take more either; the largest of the game's clips needs 3.6 MB.
    pub max_kv3_heap: u64,
    /// Also read clips and skeletons whose `DATA` or `RED2` holds an empty typed array, as older tools wrote them and
    /// the game refuses; both blocks are then written mended.
    pub lenient: bool,
}

impl Limits {
    /// Limits with this KV3 heap budget.
    pub const fn new(max_kv3_heap: u64) -> Self {
        Limits { max_kv3_heap, lenient: false }
    }

    /// Sets the lenient mode.
    pub const fn with_lenient(mut self, lenient: bool) -> Self {
        self.lenient = lenient;
        self
    }
}

impl Default for Limits {
    fn default() -> Self {
        Limits::new(s2_kv3::DEFAULT_MAX_HEAP)
    }
}

// What a KV3 block may decode to, by its length: the KV3 reader's own default.
const PER_INPUT_BYTE: u64 = 4096;
const FLOOR: u64 = 1 << 20;

/// The heap left for reading one file.
pub(crate) struct Budget {
    limit: u64,
    used: u64,
}

impl Budget {
    pub(crate) fn new(limits: Limits) -> Self {
        Budget { limit: limits.max_kv3_heap, used: 0 }
    }

    /// Decodes a block within what is left and counts what the document holds.
    pub(crate) fn decode(&mut self, block: &[u8], keep_empty_typed: bool) -> Result<Document> {
        let own = (block.len() as u64).saturating_mul(PER_INPUT_BYTE).saturating_add(FLOOR);
        let options = DecodeOptions { max_heap_bytes: Some(own.min(self.limit - self.used)), keep_empty_typed };
        let doc = s2_kv3::decode_with(block, options)?;
        let strings: u64 = doc.strings.iter().map(|s| s.len() as u64 + 24).sum();
        self.charge(strings.saturating_add(node_heap(&doc.root)))?;
        Ok(doc)
    }

    /// Counts `bytes` copied out of a block.
    pub(crate) fn charge(&mut self, bytes: u64) -> Result<()> {
        let len = self.used.saturating_add(bytes);
        if len > self.limit {
            return Err(Error::TooLarge { what: "heap bytes", len, max: self.limit });
        }
        self.used = len;
        Ok(())
    }

    /// Room for `n` values, counted before it is allocated.
    pub(crate) fn room<T>(&mut self, n: usize) -> Result<Vec<T>> {
        self.charge((n as u64).saturating_mul(size_of::<T>() as u64))?;
        Ok(Vec::with_capacity(n))
    }

    /// The items of an array, each read by `read`.
    pub(crate) fn list<T>(&mut self, at: &At<'_>, mut read: impl FnMut(&mut Budget, &At<'_>) -> Result<T>) -> Result<Vec<T>> {
        let items = at.items()?;
        let mut out = self.room(at.len())?;
        for item in items {
            out.push(read(self, &item)?);
        }
        Ok(out)
    }

    /// A copy of a string.
    pub(crate) fn text(&mut self, at: &At<'_>) -> Result<String> {
        let s = at.str()?;
        self.charge(s.len() as u64)?;
        Ok(s.to_owned())
    }

    /// A copy of a node as stored.
    pub(crate) fn node(&mut self, n: NodeRef<'_>) -> Result<Node> {
        self.charge(val_heap(n.value))?;
        Ok(Node { ty: n.ty, flag: n.flag, value: n.value.clone() })
    }

    /// A copy of an array as stored.
    pub(crate) fn array(&mut self, at: &At<'_>) -> Result<Node> {
        let _ = at.items()?.count();
        self.node(at.node)
    }
}

// About the heap a decoded node holds.
fn node_heap(n: &Node) -> u64 {
    std::mem::size_of::<Node>() as u64 + val_heap(&n.value)
}

fn val_heap(v: &Val) -> u64 {
    match v {
        Val::String(s) => s.len() as u64,
        Val::Array(a) => a.iter().map(node_heap).sum(),
        Val::Object(m) => m.iter().map(|(k, n)| k.len() as u64 + 24 + node_heap(n)).sum(),
        Val::Typed(t) => t.items.iter().map(|i| std::mem::size_of::<Val>() as u64 + val_heap(i)).sum(),
        Val::Blob(b) => b.len() as u64,
        _ => 0,
    }
}

/// The container around the `DATA` block: other blocks keep their bytes, `DATA` is written from typed values.
#[derive(Debug, Clone)]
pub(crate) struct Data {
    buf: ResourceBuf,
    index: usize,
    /// Blocks a lenient read mended, in file order.
    pub(crate) mended: Vec<usize>,
    /// The `DATA` block's KV3 header (version, format, compression).
    pub(crate) header: Header,
    /// The saver that wrote the file stored unsigned 0 and 1 as signed constants (`RED2` user data `Int64Zero`).
    pub(crate) old_saver: bool,
    /// The limits the file was read with.
    pub(crate) limits: Limits,
}

impl Data {
    /// The container, its decoded `DATA` document, which the caller reads and drops, and the heap left for copies of it.
    pub(crate) fn parse(bytes: &[u8], limits: Limits) -> Result<(Data, Document, Budget)> {
        let res = Resource::parse(bytes)?;
        let (index, block) = res.find(FourCC::DATA).ok_or(Error::MissingBlock(FourCC::DATA))?;
        let mut buf = res.to_buf();
        let mut mended = Vec::new();
        // RED2 is dropped before DATA decodes, so each may use the whole budget.
        let mut old_saver = false;
        if let Some((i, mut red)) = res.find(FourCC::RED2).and_then(|(i, b)| Some((i, Budget::new(limits).decode(b, limits.lenient).ok()?))) {
            old_saver = OLD_SAVER_MARK.parse().ok().and_then(|p| red.get(&p)).is_some_and(|n| n.ty == WireType::Int64Zero);
            if red.has_empty_typed() {
                red.normalize();
                buf.replace(i, red.encode_kept(None)?)?;
                mended.push(i);
            }
        }
        let mut budget = Budget::new(limits);
        let mut doc = budget.decode(block, limits.lenient)?;
        if doc.has_empty_typed() {
            doc.normalize();
            mended.push(index);
            mended.sort_unstable();
        }
        Ok((Data { buf, index, mended, header: doc.header, old_saver, limits }, doc, budget))
    }

    pub(crate) fn version(&self) -> u16 {
        self.buf.version()
    }

    /// The file with `doc` as its `DATA` block.
    pub(crate) fn write(&self, doc: &Document) -> Result<Vec<u8>> {
        let mut buf = self.buf.clone();
        buf.replace(self.index, doc.encode()?)?;
        Ok(buf.encode())
    }
}

// A leaf whose wire type tells the saver generation.
const OLD_SAVER_MARK: &str = "m_SpecialDependencies[0].m_nUserData";

/// Items or members of a stored node.
pub(crate) trait NodeLen {
    fn value_len(&self) -> usize;
}

impl NodeLen for Node {
    fn value_len(&self) -> usize {
        NodeRef { ty: self.ty, flag: self.flag, value: &self.value }.len()
    }
}

/// The root of a decoded document.
pub(crate) fn root(doc: &Document) -> NodeRef<'_> {
    doc.get(&Path::root()).unwrap_or(NodeRef { ty: doc.root.ty, flag: doc.root.flag, value: &doc.root.value })
}

/// A node with the path that reached it, for errors.
#[derive(Clone, Copy)]
pub(crate) struct At<'a> {
    pub(crate) node: NodeRef<'a>,
    parent: Option<&'a At<'a>>,
    seg: Seg<'a>,
}

#[derive(Clone, Copy)]
enum Seg<'a> {
    Root,
    Key(&'a str),
    Index(usize),
}

impl<'a> At<'a> {
    pub(crate) fn root(node: NodeRef<'a>) -> Self {
        At { node, parent: None, seg: Seg::Root }
    }

    pub(crate) fn path(&self) -> String {
        let mut segs = Vec::new();
        let mut at = Some(self);
        while let Some(a) = at {
            segs.push(a.seg);
            at = a.parent;
        }
        let mut s = String::new();
        for seg in segs.iter().rev() {
            match seg {
                Seg::Root => {}
                Seg::Key(k) if s.is_empty() => s.push_str(k),
                Seg::Key(k) => {
                    s.push('.');
                    s.push_str(k);
                }
                Seg::Index(i) => s.push_str(&format!("[{i}]")),
            }
        }
        s
    }

    pub(crate) fn bad<T>(&self, want: &'static str) -> Result<T> {
        Err(Error::Field { path: self.path(), want })
    }

    /// The first member with this name.
    pub(crate) fn get<'b>(&'b self, key: &'b str) -> Result<At<'b>> {
        match self.node.members().find(|(k, _)| *k == key) {
            Some((_, node)) => Ok(At { node, parent: Some(self), seg: Seg::Key(key) }),
            None => Err(Error::Missing(self.child_path(key))),
        }
    }

    fn child_path(&self, key: &str) -> String {
        let p = self.path();
        if p.is_empty() {
            key.to_string()
        } else {
            format!("{p}.{key}")
        }
    }

    /// The items of an array, typed or not.
    pub(crate) fn items<'b>(&'b self) -> Result<impl Iterator<Item = At<'b>> + 'b> {
        if !matches!(self.node.value, Val::Array(_) | Val::Typed(_)) {
            return self.bad("an array");
        }
        Ok(self.node.items().enumerate().map(move |(i, node)| At { node, parent: Some(self), seg: Seg::Index(i) }))
    }

    pub(crate) fn len(&self) -> usize {
        self.node.len()
    }

    pub(crate) fn str(&self) -> Result<&'a str> {
        match self.node.value {
            Val::String(s) => Ok(s),
            _ => self.bad("a string"),
        }
    }

    pub(crate) fn bool(&self) -> Result<bool> {
        match self.node.as_bool() {
            Some(b) => Ok(b),
            None => self.bad("a bool"),
        }
    }

    pub(crate) fn blob(&self) -> Result<&'a [u8]> {
        match self.node.as_blob() {
            Some(b) => Ok(b),
            None => self.bad("a blob"),
        }
    }

    pub(crate) fn u32(&self) -> Result<u32> {
        match integer(self.node).and_then(|v| u32::try_from(v).ok()) {
            Some(v) => Ok(v),
            None => self.bad("an integer from 0 to 2^32-1"),
        }
    }

    pub(crate) fn i32(&self) -> Result<i32> {
        match integer(self.node).and_then(|v| i32::try_from(v).ok()) {
            Some(v) => Ok(v),
            None => self.bad("a 32-bit integer"),
        }
    }

    /// `m_flValue` of a `Percentage_t` wrapper.
    pub(crate) fn percent(&self) -> Result<f32> {
        self.get("m_flValue")?.f32()
    }

    /// Any number, rounded to `f32` as the schema loader stores it.
    pub(crate) fn f32(&self) -> Result<f32> {
        match number(self.node) {
            Some(v) => Ok(v as f32),
            None => self.bad("a number"),
        }
    }

    /// A whole number of any integer type.
    pub(crate) fn int(&self) -> Result<i64> {
        match integer(self.node) {
            Some(v) => Ok(v),
            None => self.bad("an integer"),
        }
    }

    pub(crate) fn floats<const N: usize>(&self) -> Result<[f32; N]> {
        let mut out = [0.0; N];
        if !matches!(self.node.value, Val::Array(_) | Val::Typed(_)) || self.node.len() != N {
            return self.bad(match N {
                3 => "an array of 3 numbers",
                4 => "an array of 4 numbers",
                _ => "an array of 8 numbers",
            });
        }
        for (slot, item) in out.iter_mut().zip(self.items()?) {
            *slot = item.f32()?;
        }
        Ok(out)
    }

    /// Translation, scale, then rotation: the 8 floats of a `CTransform`.
    pub(crate) fn transform(&self) -> Result<Transform> {
        Ok(Transform::from_floats(self.floats::<8>()?))
    }
}

fn number(n: NodeRef<'_>) -> Option<f64> {
    match (n.ty, n.value) {
        (WireType::DoubleZero | WireType::Int64Zero | WireType::UInt32Zero, _) => Some(0.0),
        (WireType::DoubleOne | WireType::Int64One | WireType::UInt32One, _) => Some(1.0),
        (_, Val::Int(i)) => Some(*i as f64),
        (_, Val::UInt(u)) => Some(*u as f64),
        (_, Val::Float(f)) => Some(f64::from(*f)),
        (_, Val::Double(d)) => Some(*d),
        _ => None,
    }
}

fn integer(n: NodeRef<'_>) -> Option<i64> {
    match (n.ty, n.value) {
        (WireType::Int64Zero | WireType::UInt32Zero, _) => Some(0),
        (WireType::Int64One | WireType::UInt32One, _) => Some(1),
        (_, Val::Int(i)) => Some(*i),
        (_, Val::UInt(u)) => i64::try_from(*u).ok(),
        _ => None,
    }
}
