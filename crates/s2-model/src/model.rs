//! A model read in place: its blocks, the role of each, and the decoded KV3 documents.

use std::borrow::Cow;
use std::collections::HashMap;

use s2_kv3::{DecodeOptions, Document, Node, Path, Val, Value};
use s2_resource::rerl::{self, ExtRef};
use s2_resource::{FourCC, Resource};

use crate::ctrl::{Ctrl, MeshEntry};
use crate::error::{Error, RefKind, Result};
use crate::kv;

/// Heap one KV3 decode may use per input byte, as `s2-kv3` allows by default.
const PER_INPUT_BYTE: u64 = 4096;
const FLOOR: u64 = 1 << 20;
/// The most heap the decoded documents of one model may take by default.
pub const MAX_MODEL_HEAP: u64 = 1 << 30;
/// The largest decoded buffer by default.
pub const MAX_BUFFER_BYTES: u64 = 256 << 20;

/// Memory bounds and reading mode; build with [`Limits::new`] or `Limits::default()` and the `with_` methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Limits {
    /// Most heap bytes one KV3 block may take when decoded; `None` keeps the KV3 reader's default.
    pub max_heap_bytes: Option<u64>,
    /// Most heap bytes all decoded documents of the model may take together; `None` is [`Limits::model_heap_for`] of the file.
    pub max_model_heap_bytes: Option<u64>,
    /// Read KV3 blocks with empty typed arrays and mend them on write. This is a repair the engine never makes:
    /// it refuses such a block and the model does not load. Only DATA, CTRL and the meshes' MDAT blocks are
    /// mended: each empty typed array becomes the plain empty array the saver writes, and the block is written in
    /// its own version and compression (v5 when it holds what v4 cannot), strings in first-use order. Other KV3
    /// blocks (PHYS, AGRP, ASEQ) are not read here and stay as they are.
    pub lenient: bool,
    /// Largest decoded buffer, and largest decoded size one call may return or keep (`Model::vertices`, `attributes`,
    /// `triangles`; for `parts` and `default_parts` their buffers and output together); `None` is [`MAX_BUFFER_BYTES`]. A call may hold
    /// more for a moment, while a buffer unpacks or a list grows: up to 2.3 times this in the largest case measured.
    pub max_buffer_bytes: Option<u64>,
}

impl Limits {
    /// Default limits with a per-block KV3 heap limit.
    pub const fn new(max_heap_bytes: Option<u64>) -> Self {
        Limits { max_heap_bytes, max_model_heap_bytes: None, lenient: false, max_buffer_bytes: None }
    }

    /// Sets the model-wide heap limit.
    pub const fn with_model_heap(mut self, bytes: u64) -> Self {
        self.max_model_heap_bytes = Some(bytes);
        self
    }

    /// Sets the lenient mode.
    pub const fn with_lenient(mut self, lenient: bool) -> Self {
        self.lenient = lenient;
        self
    }

    /// Sets the largest decoded buffer.
    pub const fn with_max_buffer_bytes(mut self, bytes: u64) -> Self {
        self.max_buffer_bytes = Some(bytes);
        self
    }

    /// The default model-wide heap limit for a file of `len` bytes: 4096 per byte plus 1 MiB, at most [`MAX_MODEL_HEAP`].
    pub fn model_heap_for(len: usize) -> u64 {
        (len as u64).saturating_mul(PER_INPUT_BYTE).saturating_add(FLOOR).min(MAX_MODEL_HEAP)
    }

    #[cfg(feature = "mesh")]
    pub(crate) fn buffer_limit(&self) -> u64 {
        self.max_buffer_bytes.unwrap_or(MAX_BUFFER_BYTES)
    }
}

/// Which buffer list of a mesh entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BufferList {
    Vertex,
    Index,
    Tools,
}

impl BufferList {
    /// The block kind the game's files use for this list.
    pub fn expected(self) -> FourCC {
        match self {
            Self::Index => FourCC::MIDX,
            Self::Vertex | Self::Tools => FourCC::MVTX,
        }
    }
}

/// Where one buffer of a mesh is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BufferAt {
    /// A description in a `CTRL` buffer list, its bytes in its own block.
    List { mesh: usize, list: BufferList, buffer: usize },
    /// A buffer inside the mesh's old-form `MBUF` block.
    Vbib { mesh: usize, index: bool, buffer: usize },
    /// A buffer inside the mesh's old-form `TBUF` block.
    ToolsVbib { mesh: usize, buffer: usize },
}

/// What a block is for, by what refers to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Role {
    /// `DATA`, the model (`PermModelData_t`).
    Data,
    /// `CTRL`, the block map.
    Ctrl,
    /// `RERL`, the reference list (tools and packing; the engine resolves names from the documents).
    Refs,
    /// `RED2`, edit info.
    EditInfo,
    /// A mesh's `MDAT` (`CRenderMesh`).
    MeshData {
        mesh: usize,
    },
    Morph {
        mesh: usize,
    },
    Buffer {
        mesh: usize,
        list: BufferList,
        buffer: usize,
    },
    /// Old-form mesh buffers (`MBUF`).
    Vbib {
        mesh: usize,
    },
    /// Old-form tools buffers (`TBUF`).
    ToolsVbib {
        mesh: usize,
    },
    AnimGroup,
    Animation,
    Sequences,
    Physics,
    DistanceField,
}

impl Role {
    // Found by FourCC, not by an index, so the block may move.
    fn by_kind(self) -> bool {
        matches!(self, Role::Data | Role::Ctrl | Role::Refs | Role::EditInfo)
    }
}

/// Something no game file has, though the model parses: a block the engine accepts all the same, or masks it trips over.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Oddity {
    /// A buffer's block index is outside the table, points at a null block, or at a kind other than its list's.
    BufferBlock { mesh: usize, list: BufferList, buffer: usize, index: i32, got: Option<FourCC> },
    /// A block nothing refers to.
    Unreferenced { index: usize, kind: FourCC },
    /// A block with more than one role.
    Shared { index: usize },
    /// `m_refMeshGroupMasks` has fewer entries than the model has meshes. The engine gives each mesh without one
    /// every body group (`meshsystem.dll` `sub_18003ABF0`). With no entry at all and no `m_meshGroups` either
    /// (`groups` 0) its loader reads the missing first one unchecked (`sub_18001AAA0`) and likely crashes.
    MeshGroupMasks { meshes: usize, masks: usize, groups: usize },
    /// `m_refLODGroupMasks` has fewer entries than the model has meshes. The engine reads one byte per mesh with no
    /// check (`meshsystem.dll` `sub_18003A790`): likely a crash with none, whatever lies behind the array with some.
    LodMasks { meshes: usize, masks: usize },
    /// Every mesh's entry in `m_refLODGroupMasks` is 0: the model is drawn at no LOD.
    NoLod,
    /// The model has `m_meshGroups`, and `m_nDefaultMeshGroupMask` is 0 or absent: nothing is drawn until game code
    /// picks body groups (`meshsystem.dll` `sub_1800282F0`). The constructor leaves 0; that an absent field stays so
    /// after loading is likely, not proven. A mask that no mesh matches draws nothing too and is not reported, as one
    /// game model has one.
    NoDefaultGroups,
}

/// A decoded KV3 block, with the document as read kept once it is first changed.
#[derive(Debug, Clone)]
pub(crate) struct Kv3Block {
    pub(crate) index: usize,
    pub(crate) doc: Document,
    original: Option<Box<Document>>,
    // Made by an edit: always written.
    fresh: bool,
}

impl Kv3Block {
    fn new(index: usize, doc: Document) -> Self {
        Kv3Block { index, doc, original: None, fresh: false }
    }

    /// The document to change; the first call keeps a copy of it as read.
    pub(crate) fn doc_mut(&mut self) -> &mut Document {
        if self.original.is_none() {
            self.original = Some(Box::new(self.doc.clone()));
        }
        &mut self.doc
    }

    /// Whether the document differs from the block as read.
    pub(crate) fn changed(&self) -> bool {
        self.fresh || self.original.as_deref().is_some_and(|o| *o != self.doc)
    }
}

/// One mesh: its `CTRL` entry and which decoded `MDAT` it uses.
#[derive(Debug, Clone)]
pub(crate) struct MeshSlot {
    pub(crate) entry: MeshEntry,
    pub(crate) mdat: usize,
}

/// One entry of the block table as it now stands; `None` bytes is a null block.
#[derive(Debug, Clone)]
pub(crate) struct Slot<'a> {
    pub(crate) kind: FourCC,
    pub(crate) bytes: Option<Cow<'a, [u8]>>,
}

/// The model-wide heap budget for decoding.
struct Decoder {
    limit: u64,
    used: u64,
    per_block: Option<u64>,
    lenient: bool,
}

impl Decoder {
    fn decode(&mut self, index: usize, kind: FourCC, block: &[u8]) -> Result<Document> {
        let remaining = self.limit.saturating_sub(self.used);
        let own = self.per_block.unwrap_or_else(|| (block.len() as u64).saturating_mul(PER_INPUT_BYTE).saturating_add(FLOOR).min(s2_kv3::DEFAULT_MAX_HEAP));
        let options = DecodeOptions { max_heap_bytes: Some(own.min(remaining)), keep_empty_typed: self.lenient };
        let doc = match s2_kv3::decode_with(block, options) {
            Err(s2_kv3::Error::TooLarge { value, .. }) if remaining < own => {
                return Err(Error::TooLarge { need: self.used.saturating_add(value), limit: self.limit });
            }
            r => r.map_err(|source| Error::Kv3 { index, kind, source })?,
        };
        self.used = self.used.saturating_add(kv::heap(&doc));
        if self.used > self.limit {
            return Err(Error::TooLarge { need: self.used, limit: self.limit });
        }
        Ok(doc)
    }
}

/// A compiled model (`vmdl_c`) read in place and checked as `meshsystem.dll` checks it on load.
#[derive(Debug, Clone)]
pub struct Model<'a> {
    pub(crate) res: Resource<'a>,
    pub(crate) slots: Vec<Slot<'a>>,
    // The first table index whose block moved, was added or removed.
    moved_from: Option<usize>,
    pub(crate) ctrl: Option<(Kv3Block, Ctrl)>,
    pub(crate) data: Kv3Block,
    pub(crate) mdats: Vec<Kv3Block>,
    pub(crate) meshes: Vec<MeshSlot>,
    roles: Vec<Vec<Role>>,
    oddities: Vec<Oddity>,
    /// The reference list once an edit changed it.
    pub(crate) refs: Option<Vec<ExtRef>>,
    mended: Vec<usize>,
    pub(crate) limits: Limits,
    // What is left of the model-wide heap budget after parsing.
    pub(crate) heap_left: u64,
}

impl<'a> Model<'a> {
    /// Reads the container, `DATA`, `CTRL` and every mesh's `MDAT`, failing where the engine fails the load.
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        Self::parse_with(bytes, Limits::default())
    }

    /// [`Model::parse`] with memory bounds; with `limits.lenient`, KV3 blocks with empty typed arrays are read and mended.
    pub fn parse_with(bytes: &'a [u8], limits: Limits) -> Result<Self> {
        let res = Resource::parse(bytes)?;
        let slots: Vec<Slot<'a>> = res.blocks().iter().enumerate().map(|(i, b)| Slot { kind: b.kind, bytes: res.block(i).map(Cow::Borrowed) }).collect();
        let mut dec = Decoder {
            limit: limits.max_model_heap_bytes.unwrap_or_else(|| Limits::model_heap_for(bytes.len())),
            used: 0,
            per_block: limits.max_heap_bytes,
            lenient: limits.lenient,
        };
        let (data_index, data) = res.find(FourCC::DATA).ok_or(Error::NoData)?;
        let data = Kv3Block::new(data_index, dec.decode(data_index, FourCC::DATA, data)?);
        let ctrl = match res.find(FourCC::CTRL) {
            Some((i, b)) => {
                let doc = dec.decode(i, FourCC::CTRL, b)?;
                let ctrl = Ctrl::read(&doc)?;
                Some((Kv3Block::new(i, doc), ctrl))
            }
            None => None,
        };
        let mut model = Model {
            res,
            slots,
            moved_from: None,
            ctrl: None,
            data,
            mdats: Vec::new(),
            meshes: Vec::new(),
            roles: Vec::new(),
            oddities: Vec::new(),
            refs: None,
            mended: Vec::new(),
            limits,
            heap_left: 0,
        };
        if let Some((_, c)) = &ctrl {
            let mut at: HashMap<usize, usize> = HashMap::new();
            for (m, entry) in c.meshes.iter().enumerate() {
                let mdat = model.check_mesh(m, entry, &mut dec, &mut at)?;
                model.meshes.push(MeshSlot { entry: entry.clone(), mdat });
            }
            model.embedded(c)?;
        }
        model.ctrl = ctrl;
        model.heap_left = dec.limit.saturating_sub(dec.used);
        if limits.lenient {
            model.mend();
        }
        model.map_roles();
        Ok(model)
    }

    // Empty typed arrays made plain, so the blocks are written as the engine reads them.
    fn mend(&mut self) {
        let blocks = std::iter::once(&mut self.data).chain(self.ctrl.as_mut().map(|(b, _)| b)).chain(self.mdats.iter_mut());
        for b in blocks {
            if b.doc.has_empty_typed() {
                b.doc_mut().normalize();
                self.mended.push(b.index);
            }
        }
        self.mended.sort_unstable();
    }

    /// Blocks that a lenient read found with empty typed arrays and mended; written mended by [`Model::to_bytes`].
    pub fn mended(&self) -> &[usize] {
        &self.mended
    }

    // The engine's per-mesh checks, in its order; returns the position of the decoded MDAT.
    fn check_mesh(&mut self, m: usize, e: &MeshEntry, dec: &mut Decoder, at: &mut HashMap<usize, usize>) -> Result<usize> {
        let data = self.check(RefKind::MeshData, Some(m), e.data_block.into())?;
        if e.morph_block >= 0 {
            self.check(RefKind::Morph, Some(m), e.morph_block.into())?;
        }
        let bytes = self.block(data).ok_or(Error::MissingBlock { kind: RefKind::MeshData, mesh: m, index: data })?;
        if e.vbib_block != -1 {
            let vbib = self.check(RefKind::Vbib, Some(m), e.vbib_block.into())?;
            if e.tools_vbib_block >= 0 {
                self.check(RefKind::ToolsVbib, Some(m), e.tools_vbib_block.into())?;
            }
            self.block(vbib).ok_or(Error::MissingBlock { kind: RefKind::Vbib, mesh: m, index: vbib })?;
        } else if e.vertex_buffers.is_empty() {
            return Err(Error::MissingBuffers(m));
        }
        if let Some(&p) = at.get(&data) {
            return Ok(p);
        }
        let doc = dec.decode(data, FourCC::MDAT, bytes)?;
        self.mdats.push(Kv3Block::new(data, doc));
        at.insert(data, self.mdats.len() - 1);
        Ok(self.mdats.len() - 1)
    }

    fn embedded(&self, c: &Ctrl) -> Result<()> {
        if let Some(a) = c.animation {
            let count = self.slots.len();
            let all = [(RefKind::AnimGroup, a.group_block), (RefKind::Animation, a.anim_block), (RefKind::Sequences, a.seqgroup_block)];
            // Each must be in the table or -1; the engine checks all three ranges before any kind.
            if let Some(&(kind, index)) = all.iter().find(|(_, i)| *i < -1 || *i as i64 >= count as i64) {
                return Err(Error::BadBlockIndex { kind, mesh: None, index: index.into(), count });
            }
            for (kind, index) in all.into_iter().filter(|(_, i)| *i != -1) {
                self.check(kind, None, index.into())?;
            }
        }
        if let Some(p) = c.physics_block {
            self.check(RefKind::Physics, None, p.into())?;
        }
        if let Some(d) = c.distance_field_block {
            self.check(RefKind::DistanceField, None, d.into())?;
        }
        Ok(())
    }

    // Index in the table and the FourCC there, as `sub_18000C210` checks them.
    fn check(&self, kind: RefKind, mesh: Option<usize>, index: i64) -> Result<usize> {
        let count = self.slots.len();
        let found = usize::try_from(index).ok().and_then(|i| Some((i, self.slots.get(i)?.kind)));
        let (at, got) = found.ok_or(Error::BadBlockIndex { kind, mesh, index, count })?;
        if got != kind.expected() {
            return Err(Error::BadBlockType { kind, mesh, index: at, got });
        }
        Ok(at)
    }

    fn map_roles(&mut self) {
        let mut roles: Vec<Vec<Role>> = vec![Vec::new(); self.slots.len()];
        let mut odd = Vec::new();
        let mut put = |i: usize, r: Role| {
            if let Some(slot) = roles.get_mut(i) {
                slot.push(r);
            }
        };
        put(self.data.index, Role::Data);
        for (kind, role) in [(FourCC::CTRL, Role::Ctrl), (FourCC::RERL, Role::Refs), (FourCC::RED2, Role::EditInfo)] {
            if let Some(i) = self.find(kind) {
                put(i, role);
            }
        }
        let idx = |i: i32| usize::try_from(i).ok();
        for (m, slot) in self.meshes.iter().enumerate() {
            let e = &slot.entry;
            if let Some(b) = self.mdats.get(slot.mdat) {
                put(b.index, Role::MeshData { mesh: m });
            }
            for (i, role) in
                [(e.morph_block, Role::Morph { mesh: m }), (e.vbib_block, Role::Vbib { mesh: m }), (e.tools_vbib_block, Role::ToolsVbib { mesh: m })]
            {
                if let Some(i) = idx(i) {
                    put(i, role);
                }
            }
            for (list, bufs) in [(BufferList::Vertex, &e.vertex_buffers), (BufferList::Index, &e.index_buffers), (BufferList::Tools, &e.tools_buffers)] {
                for (b, d) in bufs.iter().enumerate() {
                    // Vertex and tools entries with -1 are skipped by the engine; an index entry is always read.
                    if d.block == -1 && list != BufferList::Index {
                        continue;
                    }
                    let got = idx(d.block).and_then(|i| self.slots.get(i).filter(|x| x.bytes.is_some()).map(|x| (i, x.kind)));
                    match got {
                        Some((i, kind)) => {
                            put(i, Role::Buffer { mesh: m, list, buffer: b });
                            if kind != list.expected() {
                                odd.push(Oddity::BufferBlock { mesh: m, list, buffer: b, index: d.block, got: Some(kind) });
                            }
                        }
                        None => odd.push(Oddity::BufferBlock { mesh: m, list, buffer: b, index: d.block, got: None }),
                    }
                }
            }
        }
        if let Some((_, c)) = &self.ctrl {
            let mut extra = Vec::new();
            if let Some(a) = c.animation {
                extra.extend([(a.group_block, Role::AnimGroup), (a.anim_block, Role::Animation), (a.seqgroup_block, Role::Sequences)]);
            }
            extra.extend(c.physics_block.map(|p| (p, Role::Physics)));
            extra.extend(c.distance_field_block.map(|d| (d, Role::DistanceField)));
            for (i, role) in extra {
                if let Some(i) = idx(i) {
                    put(i, role);
                }
            }
        }
        for ((i, r), b) in roles.iter_mut().enumerate().zip(&self.slots) {
            r.dedup();
            match r.len() {
                0 => odd.push(Oddity::Unreferenced { index: i, kind: b.kind }),
                1 => {}
                _ => odd.push(Oddity::Shared { index: i }),
            }
        }
        self.roles = roles;
        odd.extend(self.mask_oddities());
        self.oddities = odd;
    }

    // A mask list of another type is left to the typed views, which refuse it.
    fn mask_oddities(&self) -> Vec<Oddity> {
        let mut odd = Vec::new();
        let meshes = self.mesh_count();
        let (groups, bodies, lods) = self.mask_lists();
        if meshes == 0 {
            return odd;
        }
        if let (Some(bodies), Some(groups)) = (bodies, groups) {
            if bodies.len() < meshes {
                odd.push(Oddity::MeshGroupMasks { meshes, masks: bodies.len(), groups });
            }
        }
        if let Some(lods) = lods {
            if lods.len() < meshes {
                odd.push(Oddity::LodMasks { meshes, masks: lods.len() });
            } else if lods.iter().take(meshes).all(|m| *m == 0) {
                odd.push(Oddity::NoLod);
            }
        }
        let default = self.data_at().get("m_nDefaultMeshGroupMask").and_then(crate::kv::uint);
        if groups.is_some_and(|n| n > 0) && default.unwrap_or(0) == 0 {
            odd.push(Oddity::NoDefaultGroups);
        }
        odd
    }

    /// The container as read; block indices after a block edit are those of [`Model::block`].
    pub fn resource(&self) -> &Resource<'a> {
        &self.res
    }

    /// Number of blocks in the table as it now stands.
    pub fn block_count(&self) -> usize {
        self.slots.len()
    }

    /// A block's kind as the table now stands.
    pub fn block_kind(&self, index: usize) -> Option<FourCC> {
        self.slots.get(index).map(|s| s.kind)
    }

    /// A block's bytes as they now stand (edited KV3 documents are encoded by [`Model::to_bytes`]); `None` for a null block.
    pub fn block(&self, index: usize) -> Option<&[u8]> {
        self.slots.get(index)?.bytes.as_deref()
    }

    pub(crate) fn find(&self, kind: FourCC) -> Option<usize> {
        self.slots.iter().position(|s| s.kind == kind && s.bytes.is_some())
    }

    /// Every block's roles, by block index; empty for a block nothing refers to.
    pub fn roles(&self) -> &[Vec<Role>] {
        &self.roles
    }

    /// What this file does that no game file does; empty for every game model.
    pub fn oddities(&self) -> &[Oddity] {
        &self.oddities
    }

    /// The block map as `CTRL` states it; `None` for a model without `CTRL`.
    pub fn ctrl(&self) -> Option<&Ctrl> {
        self.ctrl.as_ref().map(|(_, c)| c)
    }

    /// The `DATA` document.
    pub fn data_document(&self) -> &Document {
        &self.data.doc
    }

    /// The `CTRL` document.
    pub fn ctrl_document(&self) -> Option<&Document> {
        self.ctrl.as_ref().map(|(b, _)| &b.doc)
    }

    /// The reference list: as edited, else as stored (empty without `RERL`).
    pub fn refs(&self) -> Result<Vec<ExtRef>> {
        if let Some(r) = &self.refs {
            return Ok(r.clone());
        }
        match self.find(FourCC::RERL).and_then(|i| self.block(i)) {
            Some(b) => Ok(rerl::read(b)?),
            None => Ok(Vec::new()),
        }
    }

    /// The file with every changed document encoded in its own version and compression, as the game's saver
    /// writes it; unchanged blocks keep their bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out: Vec<Slot<'_>> = self.slots.iter().map(|s| Slot { kind: s.kind, bytes: s.bytes.as_deref().map(Cow::Borrowed) }).collect();
        let blocks = std::iter::once(&self.data).chain(self.ctrl.as_ref().map(|(b, _)| b)).chain(&self.mdats);
        for b in blocks.filter(|b| b.changed()) {
            // Strings interned in first-use order, as the game's saver writes the edited tree.
            let mut doc = b.doc.clone();
            doc.strings = s2_kv3::Strings::new();
            // A mended block may hold what only v5 writes, as the saver would then write it.
            let bytes = if self.mended.contains(&b.index) { doc.encode_kept(None) } else { doc.encode() };
            let bytes = bytes.map_err(|source| Error::Encode { index: b.index, source })?;
            if let Some(s) = out.get_mut(b.index) {
                s.bytes = Some(Cow::Owned(bytes));
            }
        }
        let n0 = self.res.blocks().len();
        let mut from = self.moved_from.unwrap_or(n0).min(n0);
        if let Some(refs) = &self.refs {
            let stored = self.find(FourCC::RERL);
            let same = stored.and_then(|i| self.block(i)).and_then(|b| rerl::read(b).ok()).as_ref() == Some(refs);
            if !same {
                match stored {
                    Some(i) => out[i].bytes = Some(Cow::Owned(rerl::write(refs))),
                    None => {
                        out.push(Slot { kind: FourCC::RERL, bytes: Some(Cow::Owned(rerl::write(refs))) });
                        from = from.min(n0);
                    }
                }
            }
        }
        let mut buf = self.res.to_buf();
        for (i, s) in out.iter().enumerate().take(from) {
            let edited = matches!(s.bytes, Some(Cow::Owned(_))) || matches!(self.slots.get(i).map(|x| &x.bytes), Some(Some(Cow::Owned(_))));
            if let (true, Some(b)) = (edited, &s.bytes) {
                buf.replace(i, b.to_vec())?;
            }
        }
        for _ in from..n0 {
            buf.remove(from)?;
        }
        for (i, s) in out.iter().enumerate().skip(from) {
            let b = s.bytes.as_deref().ok_or(Error::Layout { index: i, reason: "a null block would have to move" })?;
            buf.push(s.kind, b.to_vec())?;
        }
        Ok(buf.encode())
    }

    // A block put at `at`; later blocks move up one index.
    fn insert_block(&mut self, at: usize, kind: FourCC, bytes: Vec<u8>) {
        self.slots.insert(at, Slot { kind, bytes: Some(Cow::Owned(bytes)) });
        self.renumber(at, true);
    }

    fn remove_block(&mut self, at: usize) -> Option<Vec<u8>> {
        let s = self.slots.remove(at);
        self.renumber(at, false);
        s.bytes.map(Cow::into_owned)
    }

    fn renumber(&mut self, at: usize, up: bool) {
        self.moved_from = Some(self.moved_from.map_or(at, |m| m.min(at)));
        let blocks = std::iter::once(&mut self.data).chain(self.ctrl.as_mut().map(|(b, _)| b)).chain(self.mdats.iter_mut());
        for b in blocks.filter(|b| b.index >= at) {
            b.index = if up { b.index + 1 } else { b.index.saturating_sub(1) };
        }
        for i in self.mended.iter_mut().filter(|i| **i >= at) {
            *i = if up { *i + 1 } else { i.saturating_sub(1) };
        }
    }

    // Whether every block from `at` on is found by kind or by nothing, and has bytes, so it may move.
    fn movable_from(&self, at: usize) -> bool {
        self.slots.iter().zip(&self.roles).skip(at).all(|(s, r)| s.bytes.is_some() && r.iter().all(|x| x.by_kind()))
    }

    fn refresh(&mut self) -> Result<()> {
        if let Some((b, c)) = &mut self.ctrl {
            *c = Ctrl::read(&b.doc)?;
        }
        self.map_roles();
        Ok(())
    }

    /// The block map read again after a buffer count changed in `CTRL`.
    #[cfg(feature = "mesh")]
    pub(crate) fn refresh_buffers(&mut self) -> Result<()> {
        self.refresh()?;
        if let Some((_, c)) = &self.ctrl {
            for (slot, e) in self.meshes.iter_mut().zip(&c.meshes) {
                slot.entry = e.clone();
            }
        }
        Ok(())
    }

    /// The `PHYS` block `CTRL.embedded_physics` points at.
    pub fn physics(&self) -> Option<&[u8]> {
        let p = usize::try_from(self.ctrl()?.physics_block?).ok()?;
        self.block(p)
    }

    /// Puts an already built `PHYS` block (KV3, `VPhysXAggregateData_t`) in the model: in place of the one `CTRL`
    /// points at, else as a new block just before `CTRL` (Valve's order) with `CTRL.embedded_physics.phys_data_block`
    /// pointing at it. A model without `CTRL` gets one. Returns the block index.
    pub fn set_physics(&mut self, block: Vec<u8>) -> Result<usize> {
        let options = DecodeOptions { max_heap_bytes: self.limits.max_heap_bytes, keep_empty_typed: false };
        let at_now = self.ctrl().and_then(|c| c.physics_block).and_then(|p| usize::try_from(p).ok());
        s2_kv3::decode_with(&block, options).map_err(|source| Error::Kv3 { index: at_now.unwrap_or(self.slots.len()), kind: FourCC::PHYS, source })?;
        if let Some(p) = at_now {
            self.slots[p].bytes = Some(Cow::Owned(block));
            return Ok(p);
        }
        let want = match &self.ctrl {
            Some((b, _)) => b.index,
            None => self.slots.iter().position(|s| [FourCC::RERL, FourCC::RED2, FourCC::DATA].contains(&s.kind)).unwrap_or(self.slots.len()),
        };
        let q = if self.movable_from(want) { want } else { self.slots.len() };
        self.insert_block(q, FourCC::PHYS, block);
        // Built in the version of the document it goes into.
        let version = self.ctrl.as_ref().map_or(self.data.doc.header.version, |(b, _)| b.doc.header.version);
        let member = Node::from_value(&Value::Object(vec![("phys_data_block".into(), Value::Int(q as i64))]), version)
            .map_err(|source| Error::Encode { index: q, source })?;
        match &mut self.ctrl {
            Some((b, _)) => {
                let index = b.index;
                let doc = b.doc_mut();
                let Val::Object(m) = &mut doc.root.value else { return Err(Error::Ctrl { path: String::new(), reason: "not a table" }) };
                if m.iter().any(|(k, _)| k == "embedded_physics") {
                    return Err(Error::Layout { index, reason: "CTRL names physics in a form the crate does not write" });
                }
                let before = ["pool_size_hint_physics", "embedded_distancefield", "pool_size_hint"];
                let pos = m.iter().position(|(k, _)| before.contains(&k.as_str())).unwrap_or(m.len());
                m.insert(pos, ("embedded_physics".into(), member));
            }
            None => {
                let h = self.data.doc.header;
                let header = s2_kv3::Header { version: h.version, format: s2_kv3::Guid::GENERIC, compression: h.compression, dict_id: 0 };
                let root = Node::new(s2_kv3::WireType::Object, Val::Object(vec![("embedded_physics".into(), member)]));
                self.insert_block(q + 1, FourCC::CTRL, Vec::new());
                let mut b = Kv3Block::new(q + 1, Document::new(header, root));
                b.fresh = true;
                self.ctrl = Some((b, Ctrl::default()));
            }
        }
        self.refresh()?;
        Ok(q)
    }

    /// Takes the `PHYS` block out and drops `CTRL.embedded_physics`; returns its bytes, `None` without physics.
    /// `pool_size_hint_physics`, which no engine code reads, is left as it is.
    pub fn remove_physics(&mut self) -> Result<Option<Vec<u8>>> {
        let Some(p) = self.ctrl().and_then(|c| c.physics_block).and_then(|p| usize::try_from(p).ok()) else { return Ok(None) };
        if self.roles.get(p).is_some_and(|r| r.len() > 1) {
            return Err(Error::Layout { index: p, reason: "the physics block has another role" });
        }
        if !self.movable_from(p + 1) {
            return Err(Error::Layout { index: p, reason: "a block after it is referenced by index" });
        }
        if let Some((b, _)) = &mut self.ctrl {
            b.doc_mut().remove_member(&Path::root(), "embedded_physics").map_err(|source| Error::Edit { index: b.index, source })?;
        }
        let bytes = self.remove_block(p);
        self.refresh()?;
        Ok(bytes)
    }
}
