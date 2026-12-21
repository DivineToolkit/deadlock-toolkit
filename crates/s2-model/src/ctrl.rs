//! The `CTRL` block read as `meshsystem.dll` reads it: mesh entries in either key form, then the embedded animation, physics and distance field.

use s2_kv3::{Document, NodeRef};

use crate::error::{Error, Result};
use crate::kv::{self, int, member};

/// Which key set a mesh entry uses. The engine reads the new keys, then lets each old key it finds override.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshForm {
    /// `m_Name`, `m_nDataBlock`, buffer lists.
    New,
    /// `name`, `data_block`, `vbib_block` (an `MBUF` block holding the buffers).
    Old,
}

/// One field of a buffer's input layout (`RenderInputLayoutField_t`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutField {
    pub semantic: String,
    pub semantic_index: i64,
    /// DXGI format number.
    pub format: i64,
    pub offset: i64,
    pub slot: i64,
    pub slot_type: String,
    pub shader_semantic: String,
}

/// A buffer description (`ModelMeshBufferData_t`) from a mesh's vertex, index or tools list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BufferDesc {
    /// Block index of the buffer bytes; -1 is no buffer (vertex and tools lists).
    pub block: i32,
    pub element_count: u32,
    /// As stored; the engine reads all 32 bits.
    pub element_size: u32,
    /// `m_bMeshoptCompressed`: the stream codec is on.
    pub coded: bool,
    pub index_sequence: bool,
    /// Absent in older descriptions.
    pub meshlet_version: Option<i64>,
    pub zstd: bool,
    /// Absent in older descriptions.
    pub usage: Option<i64>,
    pub layout: Vec<LayoutField>,
}

/// One entry of `CTRL.embedded_meshes`, with the values the engine ends up with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshEntry {
    pub form: MeshForm,
    pub name: String,
    pub mesh_index: i32,
    /// The `MDAT` block.
    pub data_block: i32,
    /// `MRPH` block or -1.
    pub morph_block: i32,
    /// `MBUF` block or -1.
    pub vbib_block: i32,
    /// `TBUF` block or -1.
    pub tools_vbib_block: i32,
    pub morph_texture: String,
    pub vertex_buffers: Vec<BufferDesc>,
    pub index_buffers: Vec<BufferDesc>,
    pub tools_buffers: Vec<BufferDesc>,
}

/// `CTRL.embedded_animation`: -1 where a block is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmbeddedAnimation {
    pub group_block: i32,
    pub anim_block: i32,
    pub seqgroup_block: i32,
}

/// The block map as the `CTRL` document states it, before any index is checked.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ctrl {
    pub meshes: Vec<MeshEntry>,
    pub animation: Option<EmbeddedAnimation>,
    pub physics_block: Option<i32>,
    pub distance_field_block: Option<i32>,
}

// The engine also reads `morph_texture` for both forms, so it does not mark an entry as old.
const OLD_KEYS: [&str; 6] = ["name", "mesh_index", "data_block", "vbib_block", "morph_block", "tools_vb_block"];

fn bad(path: impl Into<String>, reason: &'static str) -> Error {
    Error::Ctrl { path: path.into(), reason }
}

// A block index the engine reads as a 32-bit int; absent is -1.
fn index_at(n: NodeRef<'_>, key: &str, path: &str) -> Result<Option<i32>> {
    let Some(v) = member(n, key) else { return Ok(None) };
    let i = int(v).ok_or_else(|| bad(format!("{path}.{key}"), "not an integer"))?;
    i32::try_from(i).map(Some).map_err(|_| bad(format!("{path}.{key}"), "out of the 32-bit range"))
}

fn text_at(n: NodeRef<'_>, key: &str, path: &str) -> Result<Option<String>> {
    match member(n, key) {
        None => Ok(None),
        Some(v) => kv::str_of(v).map(|s| Some(s.to_owned())).ok_or_else(|| bad(format!("{path}.{key}"), "not a string")),
    }
}

impl Ctrl {
    pub fn read(doc: &Document) -> Result<Self> {
        let root = kv::root(doc);
        if !kv::is_object(root) {
            return Err(bad("", "not a table"));
        }
        let mut ctrl = Ctrl::default();
        // A non-array value gives no meshes, as the engine's count of a non-array is 0.
        if let Some(list) = member(root, "embedded_meshes").filter(|l| kv::is_array(*l)) {
            for (i, e) in list.items().enumerate() {
                ctrl.meshes.push(mesh_entry(e, &format!("embedded_meshes[{i}]"))?);
            }
        }
        if let Some(a) = member(root, "embedded_animation") {
            let p = "embedded_animation";
            ctrl.animation = Some(EmbeddedAnimation {
                group_block: index_at(a, "group_data_block", p)?.unwrap_or(-1),
                anim_block: index_at(a, "anim_data_block", p)?.unwrap_or(-1),
                seqgroup_block: index_at(a, "seqgroup_data_block", p)?.unwrap_or(-1),
            });
        }
        if let Some(p) = member(root, "embedded_physics") {
            ctrl.physics_block = Some(index_at(p, "phys_data_block", "embedded_physics")?.unwrap_or(-1));
        }
        if let Some(d) = member(root, "embedded_distancefield") {
            ctrl.distance_field_block = Some(index_at(d, "distancefield_data_block", "embedded_distancefield")?.unwrap_or(-1));
        }
        Ok(ctrl)
    }
}

fn mesh_entry(e: NodeRef<'_>, path: &str) -> Result<MeshEntry> {
    if !kv::is_object(e) {
        return Err(bad(path, "not a table"));
    }
    let form = if OLD_KEYS.iter().any(|k| member(e, k).is_some()) { MeshForm::Old } else { MeshForm::New };
    let pick = |new: &str, old: &str| -> Result<i32> { Ok(index_at(e, old, path)?.or(index_at(e, new, path)?).unwrap_or(-1)) };
    let name = text_at(e, "name", path)?.or(text_at(e, "m_Name", path)?).unwrap_or_default();
    Ok(MeshEntry {
        form,
        name,
        mesh_index: pick("m_nMeshIndex", "mesh_index")?,
        data_block: pick("m_nDataBlock", "data_block")?,
        morph_block: pick("m_nMorphBlock", "morph_block")?,
        vbib_block: pick("m_nVBIBBlock", "vbib_block")?,
        tools_vbib_block: pick("m_nToolsVBBlock", "tools_vb_block")?,
        morph_texture: text_at(e, "morph_texture", path)?.unwrap_or_default(),
        vertex_buffers: buffers(e, "m_vertexBuffers", path)?,
        index_buffers: buffers(e, "m_indexBuffers", path)?,
        tools_buffers: buffers(e, "m_toolsBuffers", path)?,
    })
}

fn buffers(e: NodeRef<'_>, key: &str, path: &str) -> Result<Vec<BufferDesc>> {
    let Some(list) = member(e, key) else { return Ok(Vec::new()) };
    let path = format!("{path}.{key}");
    if !kv::is_array(list) {
        return Err(bad(path, "not an array"));
    }
    list.items().enumerate().map(|(i, b)| buffer(b, &format!("{path}[{i}]"))).collect()
}

fn buffer(b: NodeRef<'_>, path: &str) -> Result<BufferDesc> {
    if !kv::is_object(b) {
        return Err(bad(path, "not a table"));
    }
    let flag = |k: &str| member(b, k).and_then(|v| v.as_bool()).unwrap_or(false);
    let count = |k: &str| -> Result<u32> {
        let Some(v) = member(b, k) else { return Ok(0) };
        int(v).and_then(|i| u32::try_from(i).ok()).ok_or_else(|| bad(format!("{path}.{k}"), "not a 32-bit count"))
    };
    let mut layout = Vec::new();
    if let Some(fields) = member(b, "m_inputLayoutFields") {
        for f in fields.items() {
            let s = |k: &str| member(f, k).and_then(kv::str_of).unwrap_or_default().to_owned();
            let n = |k: &str| member(f, k).and_then(int).unwrap_or(0);
            layout.push(LayoutField {
                semantic: s("m_pSemanticName"),
                semantic_index: n("m_nSemanticIndex"),
                format: n("m_Format"),
                offset: n("m_nOffset"),
                slot: n("m_nSlot"),
                slot_type: s("m_nSlotType"),
                shader_semantic: s("m_szShaderSemantic"),
            });
        }
    }
    Ok(BufferDesc {
        block: index_at(b, "m_nBlockIndex", path)?.unwrap_or(-1),
        element_count: count("m_nElementCount")?,
        element_size: count("m_nElementSizeInBytes")?,
        coded: flag("m_bMeshoptCompressed"),
        index_sequence: flag("m_bMeshoptIndexSequence"),
        meshlet_version: member(b, "m_nMeshoptMeshletEncodeVersion").and_then(int),
        zstd: flag("m_bCompressedZSTD"),
        usage: member(b, "m_nBufferUsage").and_then(int),
        layout,
    })
}
