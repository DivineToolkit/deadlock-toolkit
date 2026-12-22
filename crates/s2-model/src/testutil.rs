//! Small hand-made models in Valve's layout.

use s2_kv3::{Compression, Document, Flag, Guid, Header, Node, Val, Value, Version, WireType};
use s2_resource::rerl::{self, ExtRef};
use s2_resource::{FourCC, ResourceBuf};

pub(crate) const MAT: &str = "models/t/materials/body.vmat";
pub(crate) const SKIN: &str = "models/t/materials/body_red.vmat";

fn s(t: &str) -> Value {
    Value::String(t.to_owned())
}

fn d(v: &[f64]) -> Value {
    Value::Array(v.iter().map(|x| Value::Double(*x)).collect())
}

fn obj(m: Vec<(&str, Value)>) -> Value {
    Value::Object(m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

pub(crate) fn doc(version: Version, v: &Value) -> Document {
    let header = Header { version, format: Guid::GENERIC, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 };
    Document::new(header, Node::from_value(v, version).unwrap())
}

fn is_ref(v: &Val) -> bool {
    matches!(v, Val::String(s) if [".vmat", ".vnmgraph", ".vnmskel"].iter().any(|e| s.ends_with(e)))
}

// Resource names carry the resource flag, as the compiler writes them.
fn flag_names(n: &mut Node) {
    if is_ref(&n.value) {
        n.flag = Some(Flag::Resource);
    }
    flag_val(&mut n.value);
}

fn flag_val(v: &mut Val) {
    match v {
        Val::Array(a) => a.iter_mut().for_each(flag_names),
        Val::Object(m) => m.iter_mut().for_each(|(_, n)| flag_names(n)),
        Val::Typed(t) => {
            if t.elem == WireType::String && t.items.iter().all(is_ref) {
                t.flag = Some(Flag::Resource);
            }
            t.items.iter_mut().for_each(flag_val);
        }
        _ => {}
    }
}

/// A mesh with one draw call of `material`, two bones and the attachments given as (name, bone, offset).
pub(crate) fn mdat(version: Version, material: &str, attachments: &[(&str, &str, [f32; 3])]) -> Vec<u8> {
    let draw = obj(vec![
        ("m_nPrimitiveType", s("RENDER_PRIM_TRIANGLES")),
        ("m_nBaseVertex", Value::Int(0)),
        ("m_nVertexCount", Value::Int(3)),
        ("m_nStartIndex", Value::Int(0)),
        ("m_nIndexCount", Value::Int(3)),
        ("m_indexBuffer", obj(vec![("m_hBuffer", Value::UInt(0)), ("m_nBindOffsetBytes", Value::UInt(0))])),
        ("m_material", s(material)),
        ("m_vertexBuffers", Value::Array(vec![obj(vec![("m_hBuffer", Value::UInt(0)), ("m_nBindOffsetBytes", Value::UInt(0))])])),
    ]);
    let bone = |name: &str, parent: &str| {
        obj(vec![
            ("m_boneName", s(name)),
            ("m_parentName", s(parent)),
            ("m_invBindPose", d(&[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0])),
            ("m_bbox", obj(vec![("m_vecCenter", d(&[0.0, 0.0, 1.0])), ("m_vecSize", d(&[2.0, 2.0, 2.0]))])),
            ("m_flSphereRadius", Value::Double(1.5)),
        ])
    };
    let v = obj(vec![
        ("_class", s("CRenderMesh")),
        (
            "m_sceneObjects",
            Value::Array(vec![obj(vec![
                ("m_vMinBounds", d(&[-1.0, -1.0, 0.0])),
                ("m_vMaxBounds", d(&[1.0, 1.0, 2.0])),
                ("m_drawCalls", Value::Array(vec![draw])),
            ])]),
        ),
        ("m_skeleton", obj(vec![("m_bones", Value::Array(vec![bone("root", ""), bone("head", "root")])), ("m_nBoneWeightCount", Value::Int(4))])),
        ("m_attachments", Value::Array(Vec::new())),
        ("m_morphSet", s("")),
    ]);
    let mut doc = doc(version, &v);
    flag_names(&mut doc.root);
    for (name, bone, offset) in attachments {
        let node = crate::edit::new_attachment(crate::edit::template(version), version, name, bone, *offset, [0.0, 0.0, 0.0, 1.0]).unwrap();
        doc.push(&"m_attachments".parse().unwrap(), node).unwrap();
    }
    doc.encode().unwrap()
}

pub(crate) fn data(version: Version, meshes: usize) -> Vec<u8> {
    let v = obj(vec![
        ("m_name", s("models/t/t.vmdl")),
        (
            "m_modelInfo",
            obj(vec![
                ("m_nFlags", Value::UInt(0x80_0400)),
                ("m_vHullMin", d(&[0.0; 3])),
                ("m_vHullMax", d(&[0.0; 3])),
                ("m_vViewMin", d(&[0.0; 3])),
                ("m_vViewMax", d(&[0.0; 3])),
                ("m_flMass", Value::Double(0.0)),
                ("m_vEyePosition", d(&[0.0, 0.0, 64.0])),
                ("m_sSurfaceProperty", s("")),
                ("m_keyValueText", s("")),
            ]),
        ),
        ("m_refMeshes", Value::Array(Vec::new())),
        ("m_refMeshGroupMasks", Value::Array(vec![Value::UInt(u64::MAX); meshes])),
        ("m_refLODGroupMasks", Value::Array(vec![Value::UInt(1); meshes])),
        ("m_lodGroupSwitchDistances", d(&[0.0, 30.0])),
        ("m_meshGroups", Value::Array(vec![s("body")])),
        (
            "m_materialGroups",
            Value::Array(vec![
                obj(vec![("m_name", s("default")), ("m_materials", Value::Array(vec![s(MAT)]))]),
                obj(vec![("m_name", s("red")), ("m_materials", Value::Array(vec![s(SKIN)]))]),
            ]),
        ),
        ("m_nDefaultMeshGroupMask", Value::UInt(u64::MAX)),
        (
            "m_modelSkeleton",
            obj(vec![
                ("m_boneName", Value::Array(vec![s("root"), s("head")])),
                ("m_nParent", Value::Array(vec![Value::Int(-1), Value::Int(0)])),
                ("m_boneSphere", d(&[1.0, 2.0])),
                ("m_nFlag", Value::Array(vec![Value::UInt(0x80), Value::UInt(0x480)])),
                ("m_bonePosParent", Value::Array(vec![d(&[0.0; 3]), d(&[0.0, 0.0, 60.0])])),
                ("m_boneRotParent", Value::Array(vec![d(&[0.0, 0.0, 0.0, 1.0]), d(&[0.0, 0.0, 0.0, 1.0])])),
                ("m_boneScaleParent", d(&[1.0, 1.0])),
            ]),
        ),
        // Not the identity, so a joint left mesh-local shows.
        ("m_remappingTable", Value::Array(vec![Value::Int(1), Value::Int(0)])),
        ("m_remappingTableStarts", Value::Array(vec![Value::UInt(0); meshes])),
        ("m_animGraph2Refs", Value::Array(vec![obj(vec![("m_sIdentifier", s("")), ("m_hGraph", s("animgraphs/t.vnmgraph"))])])),
        ("m_vecNmSkeletonRefs", Value::Array(vec![s("models/t/t.vnmskel")])),
    ]);
    let mut doc = doc(version, &v);
    flag_names(&mut doc.root);
    doc.encode().unwrap()
}

/// A new-form CTRL entry for mesh `m` with its vertex, index and MDAT blocks.
pub(crate) fn entry(m: usize, vb: i64, ib: i64, mdat: i64) -> Value {
    let buf = |block: i64, size: u64| {
        obj(vec![
            ("m_nBlockIndex", Value::Int(block)),
            ("m_nElementCount", Value::UInt(3)),
            ("m_nElementSizeInBytes", Value::UInt(size)),
            ("m_bMeshoptCompressed", Value::Bool(false)),
            ("m_bMeshoptIndexSequence", Value::Bool(false)),
            ("m_bCompressedZSTD", Value::Bool(false)),
            ("m_nBufferUsage", Value::UInt(1)),
            (
                "m_inputLayoutFields",
                Value::Array(vec![obj(vec![
                    ("m_pSemanticName", s("POSITION")),
                    ("m_nSemanticIndex", Value::Int(0)),
                    ("m_Format", Value::UInt(6)),
                    ("m_nOffset", Value::Int(0)),
                    ("m_nSlot", Value::Int(0)),
                    ("m_nSlotType", s("RENDER_SLOT_PER_VERTEX")),
                    ("m_szShaderSemantic", s("PosXyz")),
                ])]),
            ),
        ])
    };
    obj(vec![
        ("m_Name", s(&format!("mesh{m}"))),
        ("m_nMeshIndex", Value::Int(m as i64)),
        ("m_nDataBlock", Value::Int(mdat)),
        ("m_nMorphBlock", Value::Int(-1)),
        ("m_vertexBuffers", Value::Array(vec![buf(vb, 12)])),
        ("m_indexBuffers", Value::Array(vec![buf(ib, 2)])),
        ("m_toolsBuffers", Value::Array(Vec::new())),
        ("m_nVBIBBlock", Value::Int(-1)),
        ("m_nToolsVBBlock", Value::Int(-1)),
    ])
}

pub(crate) fn ctrl(version: Version, meshes: Vec<Value>, extra: Vec<(&str, Value)>) -> Vec<u8> {
    let mut m = vec![("embedded_meshes", Value::Array(meshes))];
    m.extend(extra);
    doc(version, &obj(m)).encode().unwrap()
}

pub(crate) fn phys(block: i64) -> (&'static str, Value) {
    ("embedded_physics", obj(vec![("phys_data_block", Value::Int(block))]))
}

/// Blocks in Valve's order, the table built from `blocks`; RERL names the materials.
pub(crate) fn file(blocks: Vec<(FourCC, Vec<u8>)>) -> Vec<u8> {
    let mut buf = ResourceBuf::new(1);
    for (k, b) in blocks {
        buf.push(k, b).unwrap();
    }
    buf.encode()
}

pub(crate) fn refs() -> Vec<u8> {
    let mut r = vec![ExtRef::named(MAT), ExtRef::named(SKIN), ExtRef::named("animgraphs/t.vnmgraph")];
    r.sort_by(|a, b| a.name.cmp(&b.name));
    rerl::write(&r)
}

/// Two meshes (blocks 0..6), physics at 6, CTRL 7, RERL 8, RED2 9, DATA 10; both meshes carry `standing_pivot` and `near_00`.
pub(crate) fn two_meshes(version: Version) -> Vec<u8> {
    let att = [("standing_pivot", "root", [0.0, 0.0, 60.0]), ("near_00", "head", [-50.0, 20.0, 5.0])];
    let physics = doc(version, &obj(vec![("m_parts", Value::Array(Vec::new()))])).encode().unwrap();
    file(vec![
        (FourCC::MVTX, vec![0; 36]),
        (FourCC::MIDX, vec![0, 0, 1, 0, 2, 0]),
        (FourCC::MDAT, mdat(version, MAT, &att)),
        (FourCC::MVTX, vec![1; 36]),
        (FourCC::MIDX, vec![0, 0, 1, 0, 2, 0]),
        (FourCC::MDAT, mdat(version, MAT, &att)),
        (FourCC::PHYS, physics),
        (FourCC::CTRL, ctrl(version, vec![entry(0, 0, 1, 2), entry(1, 3, 4, 5)], vec![phys(6)])),
        (FourCC::RERL, refs()),
        (FourCC::RED2, doc(version, &obj(vec![])).encode().unwrap()),
        (FourCC::DATA, data(version, 2)),
    ])
}

/// One old-form mesh: MDAT 0, MBUF 1, TBUF 2, CTRL 3, RERL 4, RED2 5, DATA 6.
pub(crate) fn old_form(version: Version) -> Vec<u8> {
    let e = obj(vec![
        ("name", s("unnamed_1")),
        ("mesh_index", Value::Int(0)),
        ("data_block", Value::Int(0)),
        ("vbib_block", Value::Int(1)),
        ("morph_block", Value::Int(-1)),
        ("tools_vb_block", Value::Int(2)),
        ("morph_texture", s("")),
    ]);
    let c = doc(version, &obj(vec![("embedded_meshes", Value::Array(vec![e])), ("pool_size_hint_mesh", Value::Int(144)), ("pool_size_hint", Value::Int(208))]))
        .encode()
        .unwrap();
    file(vec![
        (FourCC::MDAT, mdat(version, MAT, &[])),
        (FourCC::MBUF, vec![0; 16]),
        (FourCC::TBUF, vec![0; 16]),
        (FourCC::CTRL, c),
        (FourCC::RERL, refs()),
        (FourCC::RED2, doc(version, &obj(vec![])).encode().unwrap()),
        (FourCC::DATA, data(version, 1)),
    ])
}

/// A layout field of semantic index 0.
#[cfg(feature = "mesh")]
pub(crate) fn field(name: &str, format: u64, offset: i64) -> Value {
    field_at(name, 0, format, offset)
}

/// A layout field.
#[cfg(feature = "mesh")]
pub(crate) fn field_at(name: &str, index: i64, format: u64, offset: i64) -> Value {
    obj(vec![
        ("m_pSemanticName", Value::String(name.into())),
        ("m_nSemanticIndex", Value::Int(index)),
        ("m_Format", Value::UInt(format)),
        ("m_nOffset", Value::Int(offset)),
        ("m_nSlot", Value::Int(0)),
        ("m_nSlotType", Value::String("RENDER_SLOT_PER_VERTEX".into())),
        ("m_szShaderSemantic", Value::String(String::new())),
    ])
}

#[cfg(feature = "mesh")]
/// One mesh whose two vertices are `vertices` (raw), laid out by `fields` at `stride`.
pub(crate) fn skinned(stride: u64, fields: Vec<Value>, vertices: Vec<u8>) -> Vec<u8> {
    let v = Version::V5;
    let buf = |block: i64, count: u64, size: u64, layout: Vec<Value>| {
        obj(vec![
            ("m_nBlockIndex", Value::Int(block)),
            ("m_nElementCount", Value::UInt(count)),
            ("m_nElementSizeInBytes", Value::UInt(size)),
            ("m_bMeshoptCompressed", Value::Bool(false)),
            ("m_bMeshoptIndexSequence", Value::Bool(false)),
            ("m_bCompressedZSTD", Value::Bool(false)),
            ("m_inputLayoutFields", Value::Array(layout)),
        ])
    };
    let entry = obj(vec![
        ("m_Name", Value::String("mesh0".into())),
        ("m_nMeshIndex", Value::Int(0)),
        ("m_nDataBlock", Value::Int(2)),
        ("m_nMorphBlock", Value::Int(-1)),
        ("m_vertexBuffers", Value::Array(vec![buf(0, 2, stride, fields)])),
        ("m_indexBuffers", Value::Array(vec![buf(1, 3, 2, vec![])])),
        ("m_toolsBuffers", Value::Array(vec![])),
    ]);
    file(vec![
        (FourCC::MVTX, vertices),
        (FourCC::MIDX, vec![0, 0, 1, 0, 1, 0]),
        (FourCC::MDAT, mdat(v, MAT, &[])),
        (FourCC::CTRL, ctrl(v, vec![entry], vec![])),
        (FourCC::RERL, refs()),
        (FourCC::DATA, data(v, 1)),
    ])
}

#[cfg(feature = "mesh")]
/// A buffer description for [`one_mesh`]: the stream codec with ZSTD, ZSTD alone, or raw.
pub(crate) fn buffer(block: i64, count: u64, size: u64, (coded, zstd): (bool, bool), layout: Vec<Value>) -> Value {
    obj(vec![
        ("m_nBlockIndex", Value::Int(block)),
        ("m_nElementCount", Value::UInt(count)),
        ("m_nElementSizeInBytes", Value::UInt(size)),
        ("m_bMeshoptCompressed", Value::Bool(coded)),
        ("m_bMeshoptIndexSequence", Value::Bool(false)),
        ("m_bCompressedZSTD", Value::Bool(zstd)),
        ("m_inputLayoutFields", Value::Array(layout)),
    ])
}

#[cfg(feature = "mesh")]
/// One mesh over a vertex block (0) and an index block (1), with a draw call per (vertex buffer, start index, index count).
pub(crate) fn one_mesh(vertices: Vec<u8>, indices: Vec<u8>, vertex_buffers: Vec<Value>, index_buffer: Value, draws: &[(u64, i64, i64)]) -> Vec<u8> {
    let v = Version::V5;
    let bind = |h: u64| obj(vec![("m_hBuffer", Value::UInt(h)), ("m_nBindOffsetBytes", Value::UInt(0))]);
    let draws = draws
        .iter()
        .map(|&(vb, start, count)| {
            obj(vec![
                ("m_nPrimitiveType", s("RENDER_PRIM_TRIANGLES")),
                ("m_nBaseVertex", Value::Int(0)),
                ("m_nVertexCount", Value::Int(3)),
                ("m_nStartIndex", Value::Int(start)),
                ("m_nIndexCount", Value::Int(count)),
                ("m_indexBuffer", bind(0)),
                ("m_material", s(MAT)),
                ("m_vertexBuffers", Value::Array(vec![bind(vb)])),
            ])
        })
        .collect();
    let object = obj(vec![("m_vMinBounds", d(&[0.0; 3])), ("m_vMaxBounds", d(&[0.0; 3])), ("m_drawCalls", Value::Array(draws))]);
    let mesh = obj(vec![
        ("_class", s("CRenderMesh")),
        ("m_sceneObjects", Value::Array(vec![object])),
        ("m_skeleton", obj(vec![("m_bones", Value::Array(vec![])), ("m_nBoneWeightCount", Value::Int(4))])),
        ("m_attachments", Value::Array(vec![])),
        ("m_morphSet", s("")),
    ]);
    let entry = obj(vec![
        ("m_Name", s("mesh0")),
        ("m_nMeshIndex", Value::Int(0)),
        ("m_nDataBlock", Value::Int(2)),
        ("m_nMorphBlock", Value::Int(-1)),
        ("m_vertexBuffers", Value::Array(vertex_buffers)),
        ("m_indexBuffers", Value::Array(vec![index_buffer])),
        ("m_toolsBuffers", Value::Array(vec![])),
    ]);
    file(vec![
        (FourCC::MVTX, vertices),
        (FourCC::MIDX, indices),
        (FourCC::MDAT, doc(v, &mesh).encode().unwrap()),
        (FourCC::CTRL, ctrl(v, vec![entry], vec![])),
        (FourCC::RERL, refs()),
        (FourCC::DATA, data(v, 1)),
    ])
}
