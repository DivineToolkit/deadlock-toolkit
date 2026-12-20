//! A model read in place: its blocks, the role of each, and the decoded KV3 documents.

use s2_kv3::{DecodeOptions, Document};
use s2_resource::rerl::{self, ExtRef};
use s2_resource::{FourCC, Resource};

use crate::ctrl::{Ctrl, MeshEntry};
use crate::error::{Error, RefKind, Result};

/// Memory bounds for reading; build with [`Limits::new`] or `Limits::default()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Limits {
    /// Most heap bytes one KV3 block may take when decoded; `None` keeps the KV3 reader's default.
    pub max_heap_bytes: Option<u64>,
}

impl Limits {
    pub const fn new(max_heap_bytes: Option<u64>) -> Self {
        Limits { max_heap_bytes }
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

/// Something the engine accepts that no game file has.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Oddity {
    /// A buffer's block index is outside the table, points at a null block, or at a kind other than its list's.
    BufferBlock { mesh: usize, list: BufferList, buffer: usize, index: i32, got: Option<FourCC> },
    /// A block nothing refers to.
    Unreferenced { index: usize, kind: FourCC },
    /// A block with more than one role.
    Shared { index: usize },
}

/// A decoded KV3 block, with the document as read kept once it is first changed.
#[derive(Debug, Clone)]
pub(crate) struct Kv3Block {
    pub(crate) index: usize,
    pub(crate) doc: Document,
    original: Option<Box<Document>>,
}

impl Kv3Block {
    fn new(index: usize, doc: Document) -> Self {
        Kv3Block { index, doc, original: None }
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
        self.original.as_deref().is_some_and(|o| *o != self.doc)
    }
}

/// One mesh: its `CTRL` entry and which decoded `MDAT` it uses.
#[derive(Debug, Clone)]
pub(crate) struct MeshSlot {
    pub(crate) entry: MeshEntry,
    pub(crate) mdat: usize,
}

/// A compiled model (`vmdl_c`) read in place and checked as `meshsystem.dll` checks it on load.
#[derive(Debug, Clone)]
pub struct Model<'a> {
    pub(crate) res: Resource<'a>,
    pub(crate) ctrl: Option<(Kv3Block, Ctrl)>,
    pub(crate) data: Kv3Block,
    pub(crate) mdats: Vec<Kv3Block>,
    pub(crate) meshes: Vec<MeshSlot>,
    roles: Vec<Vec<Role>>,
    oddities: Vec<Oddity>,
    /// The reference list once an edit changed it.
    pub(crate) refs: Option<Vec<ExtRef>>,
}

impl<'a> Model<'a> {
    /// Reads the container, `DATA`, `CTRL` and every mesh's `MDAT`, failing where the engine fails the load.
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        Self::parse_with(bytes, Limits::default())
    }

    pub fn parse_with(bytes: &'a [u8], limits: Limits) -> Result<Self> {
        let res = Resource::parse(bytes)?;
        let options = DecodeOptions { max_heap_bytes: limits.max_heap_bytes, ..Default::default() };
        let kinds: Vec<FourCC> = res.blocks().iter().map(|b| b.kind).collect();
        let decode = |index: usize, block: &[u8]| {
            let kind = kinds.get(index).copied().unwrap_or(FourCC::DATA);
            s2_kv3::decode_with(block, options).map_err(|source| Error::Kv3 { index, kind, source })
        };
        let (data_index, data) = res.find(FourCC::DATA).ok_or(Error::NoData)?;
        let data = Kv3Block::new(data_index, decode(data_index, data)?);
        let ctrl = match res.find(FourCC::CTRL) {
            Some((i, b)) => {
                let doc = decode(i, b)?;
                let ctrl = Ctrl::read(&doc)?;
                Some((Kv3Block::new(i, doc), ctrl))
            }
            None => None,
        };
        let mut model = Model { res, ctrl: None, data, mdats: Vec::new(), meshes: Vec::new(), roles: Vec::new(), oddities: Vec::new(), refs: None };
        if let Some((_, c)) = &ctrl {
            for (m, entry) in c.meshes.iter().enumerate() {
                let mdat = model.check_mesh(m, entry, &decode)?;
                model.meshes.push(MeshSlot { entry: entry.clone(), mdat });
            }
            model.embedded(c)?;
        }
        model.ctrl = ctrl;
        model.map_roles();
        Ok(model)
    }

    // The engine's per-mesh checks, in its order; returns the position of the decoded MDAT.
    fn check_mesh(&mut self, m: usize, e: &MeshEntry, decode: &impl Fn(usize, &[u8]) -> Result<Document>) -> Result<usize> {
        let data = self.check(RefKind::MeshData, Some(m), e.data_block.into())?;
        if e.morph_block >= 0 {
            self.check(RefKind::Morph, Some(m), e.morph_block.into())?;
        }
        let bytes = self.res.block(data).ok_or(Error::MissingBlock { kind: RefKind::MeshData, mesh: m, index: data })?;
        if e.vbib_block != -1 {
            let vbib = self.check(RefKind::Vbib, Some(m), e.vbib_block.into())?;
            if e.tools_vbib_block >= 0 {
                self.check(RefKind::ToolsVbib, Some(m), e.tools_vbib_block.into())?;
            }
            self.res.block(vbib).ok_or(Error::MissingBlock { kind: RefKind::Vbib, mesh: m, index: vbib })?;
        } else if e.vertex_buffers.is_empty() {
            return Err(Error::MissingBuffers(m));
        }
        if let Some(at) = self.mdats.iter().position(|b| b.index == data) {
            return Ok(at);
        }
        self.mdats.push(Kv3Block::new(data, decode(data, bytes)?));
        Ok(self.mdats.len() - 1)
    }

    fn embedded(&self, c: &Ctrl) -> Result<()> {
        if let Some(a) = c.animation {
            let count = self.res.blocks().len();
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
        let count = self.res.blocks().len();
        let found = usize::try_from(index).ok().and_then(|i| Some((i, self.res.blocks().get(i)?.kind)));
        let (at, got) = found.ok_or(Error::BadBlockIndex { kind, mesh, index, count })?;
        if got != kind.expected() {
            return Err(Error::BadBlockType { kind, mesh, index: at, got });
        }
        Ok(at)
    }

    fn map_roles(&mut self) {
        let blocks = self.res.blocks();
        let mut roles: Vec<Vec<Role>> = vec![Vec::new(); blocks.len()];
        let mut odd = Vec::new();
        let mut put = |i: usize, r: Role| {
            if let Some(slot) = roles.get_mut(i) {
                slot.push(r);
            }
        };
        put(self.data.index, Role::Data);
        for (kind, role) in [(FourCC::CTRL, Role::Ctrl), (FourCC::RERL, Role::Refs), (FourCC::RED2, Role::EditInfo)] {
            if let Some((i, _)) = self.res.find(kind) {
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
                    let got = idx(d.block).and_then(|i| blocks.get(i).filter(|x| !x.is_null()).map(|x| (i, x.kind)));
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
        for ((i, r), b) in roles.iter_mut().enumerate().zip(blocks) {
            r.dedup();
            match r.len() {
                0 => odd.push(Oddity::Unreferenced { index: i, kind: b.kind }),
                1 => {}
                _ => odd.push(Oddity::Shared { index: i }),
            }
        }
        self.roles = roles;
        self.oddities = odd;
    }

    pub fn resource(&self) -> &Resource<'a> {
        &self.res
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
        match self.res.find(FourCC::RERL) {
            Some((_, b)) => Ok(rerl::read(b)?),
            None => Ok(Vec::new()),
        }
    }

    /// The file with every changed document encoded in its own version and compression, as the game's saver
    /// writes it; unchanged blocks keep their bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut buf = self.res.to_buf();
        let blocks = std::iter::once(&self.data).chain(self.ctrl.as_ref().map(|(b, _)| b)).chain(&self.mdats);
        for b in blocks.filter(|b| b.changed()) {
            // Strings interned in first-use order, as the game's saver writes the edited tree.
            let mut doc = b.doc.clone();
            doc.strings = s2_kv3::Strings::new();
            let bytes = doc.encode().map_err(|source| Error::Encode { index: b.index, source })?;
            buf.replace(b.index, bytes)?;
        }
        if let Some(refs) = &self.refs {
            let stored = self.res.find(FourCC::RERL);
            if stored.and_then(|(_, b)| rerl::read(b).ok()).as_ref() != Some(refs) {
                match stored {
                    Some((i, _)) => buf.replace(i, rerl::write(refs))?,
                    None => {
                        buf.push(FourCC::RERL, rerl::write(refs))?;
                    }
                }
            }
        }
        Ok(buf.encode())
    }
}
