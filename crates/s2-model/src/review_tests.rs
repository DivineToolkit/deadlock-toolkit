//! Camera names, whole-attachment copies, physics blocks, the model-wide budget, lenient reading and the newer edits.

use std::time::{Duration, Instant};

use s2_kv3::{Compression, Document, Path, Value, Version};
use s2_resource::{FourCC, Resource};

use crate::testutil::{ctrl, data, doc, entry, file, mdat, old_form, phys, refs, two_meshes, MAT};
use crate::{AttachmentEdit, CameraUse, Error, Limits, Model, RefKind};

const VERSIONS: [Version; 2] = [Version::V4, Version::V5];

fn block_doc(f: &[u8], i: usize) -> Document {
    s2_kv3::decode(Resource::parse(f).unwrap().block(i).unwrap()).unwrap()
}

/// Two meshes whose MDATs carry the attachments given per mesh; blocks as in `two_meshes`.
fn meshes_with(version: Version, a: &[(&str, &str, [f32; 3])], b: &[(&str, &str, [f32; 3])]) -> Vec<u8> {
    file(vec![
        (FourCC::MVTX, vec![0; 36]),
        (FourCC::MIDX, vec![0, 0, 1, 0, 2, 0]),
        (FourCC::MDAT, mdat(version, MAT, a)),
        (FourCC::MVTX, vec![1; 36]),
        (FourCC::MIDX, vec![0, 0, 1, 0, 2, 0]),
        (FourCC::MDAT, mdat(version, MAT, b)),
        (FourCC::CTRL, ctrl(version, vec![entry(0, 0, 1, 2), entry(1, 3, 4, 5)], vec![])),
        (FourCC::RERL, refs()),
        (FourCC::DATA, data(version, 2)),
    ])
}

#[test]
fn camera_attachments_follow_the_engine_and_the_models_own_data() {
    let v = Version::V5;
    let att = [
        ("standing_pivot", "root", [0.0; 3]),
        ("near_00", "head", [0.0; 3]),
        ("near_01", "head", [0.0; 3]),
        ("near_03", "head", [0.0; 3]),
        ("portrait_camera", "head", [0.0; 3]),
        ("portrait_camera_attach", "head", [0.0; 3]),
        ("roster_camera", "head", [0.0; 3]),
    ];
    let f = meshes_with(v, &att, &att);
    let mut m = Model::parse(&f).unwrap();
    let text = "<!-- kv3 encoding:text:version{e21c7f3c-8a33-41c5-9977-a76d3a32aa0d} format:vmdlkeys4:version{9f5c1002-f19f-470c-bd42-c3c26c063d33} -->\n{\n\
        CitadelModelSceneData_t = { m_scenes = { hero_reveal = { m_settings = { hero_root = { m_strAttachmentName = \"portrait_camera_attach\" } } } } }\n\
        AttachmentCameraData = [ { camera_name = \"\" attachment_name = \"ROSTER_camera\" }, { attachment_name = \"gone\" }, { attachment_name = \"\" } ]\n}";
    m.set_key_value_text(text).unwrap();
    let found = m.camera_attachments().unwrap();
    assert!(found.text_problem.is_none());
    let cams = found.attachments;
    let names: Vec<&str> = cams.iter().map(|c| c.name.as_str()).collect();
    // near_03 is past the gap at near_02, so the engine never reads it.
    assert_eq!(names, ["standing_pivot", "near_00", "near_01", "portrait_camera", "portrait_camera_attach", "ROSTER_camera", "gone"]);
    assert_eq!(cams[2].uses, [CameraUse::PoseSet { set: "near", index: 1 }]);
    assert_eq!(cams[4].uses, [CameraUse::Scene { scene: "hero_reveal".into() }]);
    assert_eq!((cams[5].uses.as_slice(), cams[5].present), (&[CameraUse::Tool][..], true));
    assert!(!cams[6].present);
    assert!(matches!(m.set_key_value_text("{ a = "), Err(Error::KeyValueText(_))));
}

#[test]
fn a_mesh_without_the_attachment_gets_all_of_it() {
    for v in VERSIONS {
        let f = meshes_with(v, &[("near_00", "head", [1.0, 2.0, 3.0])], &[]);
        let mut m = Model::parse(&f).unwrap();
        assert!(!m.attachments_agree().unwrap());
        m.set_attachment("NEAR_00", &AttachmentEdit { bone: Some("root".into()), ..Default::default() }).unwrap();
        let g = m.to_bytes().unwrap();
        let m2 = Model::parse(&g).unwrap();
        assert!(m2.attachments_agree().unwrap());
        let a = &m2.mesh(1).unwrap().attachments().unwrap()[0];
        assert_eq!((a.key.as_str(), a.influences[0].bone.as_str(), a.influences[0].offset), ("near_00", "root", [1.0, 2.0, 3.0]));
        // The copy keeps the wire shape of the first mesh's entry.
        let shape = |i: usize| block_doc(&g, i).leaves_at(&"m_attachments[0]".parse().unwrap()).unwrap().map(|(_, n)| (n.ty, n.flag)).collect::<Vec<_>>();
        assert_eq!(shape(2), shape(5));
    }
    // Meshes that have it but disagree are refused.
    let f = meshes_with(Version::V5, &[("near_00", "head", [1.0, 2.0, 3.0])], &[("near_00", "head", [0.0; 3])]);
    let mut m = Model::parse(&f).unwrap();
    assert!(matches!(m.set_attachment("near_00", &AttachmentEdit::default()), Err(Error::AttachmentsDisagree(_))));
    assert_eq!(m.to_bytes().unwrap(), f);
}

#[test]
fn removing_and_flag_edits_reach_every_mesh() {
    let v = Version::V5;
    let f = two_meshes(v);
    let mut m = Model::parse(&f).unwrap();
    let e = AttachmentEdit { weight: Some(0.5), root_transform: Some(true), ignore_rotation: Some(true), ..Default::default() };
    m.set_attachment("near_00", &e).unwrap();
    let a = m.attachments().unwrap().into_iter().find(|a| a.key == "near_00").unwrap();
    assert_eq!((a.influences[0].weight, a.influences[0].root_transform, a.ignore_rotation), (0.5, true, true));
    assert!(m.attachments_agree().unwrap());
    m.remove_attachment("Near_00").unwrap();
    m.remove_attachment("standing_pivot").unwrap();
    assert!(matches!(m.remove_attachment("near_00"), Err(Error::NoAttachment(_))));
    let g = m.to_bytes().unwrap();
    let m2 = Model::parse(&g).unwrap();
    assert!(m2.attachments().unwrap().is_empty());
    // An emptied list is the plain array the saver writes, never an empty typed array.
    assert_eq!(block_doc(&g, 2).get(&"m_attachments".parse().unwrap()).unwrap().ty, s2_kv3::WireType::Array);
}

#[test]
fn material_names_are_checked() {
    let f = two_meshes(Version::V5);
    let mut m = Model::parse(&f).unwrap();
    for bad in ["", "a/b.vmat_c", "a/b.vtex", "a/b_c"] {
        assert!(matches!(m.replace_material(MAT, bad), Err(Error::MaterialName { .. })), "{bad}");
        assert!(matches!(m.set_draw_material(0, 0, 0, bad), Err(Error::MaterialName { .. })), "{bad}");
    }
    m.replace_material(MAT, "a/B.VMAT").unwrap();
}

#[test]
fn bones_are_checked_against_the_meshes_when_the_model_has_none() {
    let v = Version::V5;
    let f = meshes_with(v, &[("near_00", "head", [0.0; 3])], &[("near_00", "head", [0.0; 3])]);
    let mut m = Model::parse(&f).unwrap();
    m.data.doc_mut().remove_member(&Path::root(), "m_modelSkeleton").unwrap();
    assert!(m.skeleton().unwrap().is_empty());
    assert!(matches!(m.set_attachment("near_00", &AttachmentEdit { bone: Some("tail".into()), ..Default::default() }), Err(Error::NoBone(_))));
    m.set_attachment("near_00", &AttachmentEdit { bone: Some("root".into()), ..Default::default() }).unwrap();
}

#[test]
fn physics_comes_out_and_goes_back_byte_for_byte() {
    for v in VERSIONS {
        let f = two_meshes(v);
        let mut m = Model::parse(&f).unwrap();
        let phys_bytes = m.physics().unwrap().to_vec();
        assert_eq!(m.remove_physics().unwrap(), Some(phys_bytes.clone()));
        assert_eq!(m.remove_physics().unwrap(), None);
        let g = m.to_bytes().unwrap();
        let m2 = Model::parse(&g).unwrap();
        assert!(m2.oddities().is_empty(), "{:?}", m2.oddities());
        assert_eq!((m2.ctrl().unwrap().physics_block, m2.block_count()), (None, 10));
        assert_eq!(m.set_physics(phys_bytes.clone()).unwrap(), 6);
        assert_eq!(m.to_bytes().unwrap(), f);
        // Replacing in place keeps every other block.
        let other = doc(v, &Value::Object(vec![("m_parts".into(), Value::Array(vec![Value::Int(1)]))])).encode().unwrap();
        assert_eq!(m.set_physics(other.clone()).unwrap(), 6);
        let h = m.to_bytes().unwrap();
        assert_eq!(Model::parse(&h).unwrap().physics(), Some(&other[..]));
        assert!(matches!(m.set_physics(vec![1, 2, 3]), Err(Error::Kv3 { kind: FourCC::PHYS, .. })));
    }
}

#[test]
fn physics_is_added_before_ctrl_and_after_the_hints_it_follows() {
    let v = Version::V4;
    let f = old_form(v);
    let mut m = Model::parse(&f).unwrap();
    let p = doc(v, &Value::Object(vec![])).encode().unwrap();
    assert_eq!(m.set_physics(p.clone()).unwrap(), 3);
    let g = m.to_bytes().unwrap();
    let m2 = Model::parse(&g).unwrap();
    assert_eq!((m2.block_kind(3), m2.block_kind(4), m2.ctrl().unwrap().physics_block), (Some(FourCC::PHYS), Some(FourCC::CTRL), Some(3)));
    let keys: Vec<String> = m2.ctrl_document().unwrap().get(&Path::root()).unwrap().members().map(|(k, _)| k.to_owned()).collect();
    assert_eq!(keys, ["embedded_meshes", "pool_size_hint_mesh", "embedded_physics", "pool_size_hint"]);
    // A model without CTRL gets one after the new block.
    let bare = file(vec![(FourCC::RERL, refs()), (FourCC::RED2, doc(v, &Value::Object(vec![])).encode().unwrap()), (FourCC::DATA, data(v, 0))]);
    let mut b = Model::parse(&bare).unwrap();
    assert_eq!(b.set_physics(p.clone()).unwrap(), 0);
    let bytes = b.to_bytes().unwrap();
    let out = Model::parse(&bytes).unwrap();
    assert_eq!((out.block_kind(1), out.physics()), (Some(FourCC::CTRL), Some(&p[..])));
    assert!(out.oddities().is_empty(), "{:?}", out.oddities());
}

// An MDAT whose typed array of `n` items costs about 32 bytes each to hold and almost nothing to store.
fn heavy_mdat(version: Version, n: usize) -> Vec<u8> {
    let mut d = s2_kv3::decode(&mdat(version, MAT, &[])).unwrap();
    let node = s2_kv3::Node::from_value(&Value::Array(vec![Value::Bool(true); n]), version).unwrap();
    d.insert_member(&Path::root(), "x", node).unwrap();
    d.encode().unwrap()
}

#[test]
fn the_heap_limit_bounds_the_whole_model_and_fails_fast() {
    let v = Version::V5;
    let n = 60;
    let mut blocks = vec![(FourCC::MVTX, vec![0; 36]), (FourCC::MIDX, vec![0; 6])];
    let one = heavy_mdat(v, 20_000);
    blocks.extend((0..n).map(|_| (FourCC::MDAT, one.clone())));
    let entries = (0..n).map(|i| entry(i, 0, 1, 2 + i as i64)).collect();
    blocks.extend([(FourCC::CTRL, ctrl(v, entries, vec![])), (FourCC::DATA, data(v, n))]);
    let f = file(blocks);
    // Each block is within its own limit; together they are not.
    assert!(Model::parse_with(&f, Limits::default().with_model_heap(1 << 30)).is_ok());
    let start = Instant::now();
    let limit = 4 << 20;
    assert!(matches!(Model::parse_with(&f, Limits::default().with_model_heap(limit)), Err(Error::TooLarge { limit: l, .. }) if l == limit));
    assert!(start.elapsed() < Duration::from_secs(5));
    // The default follows the file's length.
    assert_eq!(Limits::model_heap_for(1000), 4096 * 1000 + (1 << 20));
    assert_eq!(Limits::model_heap_for(usize::MAX), crate::MAX_MODEL_HEAP);
}

// An uncompressed MDAT with one empty typed array, as older tools wrote.
fn empty_typed_mdat(version: Version) -> Vec<u8> {
    let with = |n: usize| {
        let mut d = s2_kv3::decode(&mdat(version, MAT, &[])).unwrap();
        d.header.compression = Compression::None;
        let node = s2_kv3::Node::from_value(&Value::Array(vec![Value::Int(7); n]), version).unwrap();
        d.insert_member(&Path::root(), "x", node).unwrap();
        d.encode().unwrap()
    };
    let (one, two) = (with(1), with(2));
    // The count: the first byte that is 1 with one item and 2 with two.
    let at = (0..one.len()).find(|&i| one[i] == 1 && two[i] == 2).unwrap();
    assert_eq!((one[at], two[at]), (1, 2));
    let mut out = with(1);
    out[at] = 0;
    out
}

#[test]
fn lenient_reading_mends_empty_typed_arrays() {
    for v in VERSIONS {
        let bad = empty_typed_mdat(v);
        let f = file(vec![
            (FourCC::MVTX, vec![0; 36]),
            (FourCC::MIDX, vec![0; 6]),
            (FourCC::MDAT, bad),
            (FourCC::CTRL, ctrl(v, vec![entry(0, 0, 1, 2)], vec![])),
            (FourCC::DATA, data(v, 1)),
        ]);
        let e = Model::parse(&f).unwrap_err();
        assert!(matches!(e, Error::Kv3 { index: 2, source: s2_kv3::Error::EmptyTypedArray, .. }), "{e}");
        let m = Model::parse_with(&f, Limits::default().with_lenient(true)).unwrap();
        assert_eq!(m.mended(), [2]);
        let g = m.to_bytes().unwrap();
        let fixed = Model::parse(&g).unwrap();
        assert!(fixed.mended().is_empty());
        assert_eq!(fixed.mesh(0).unwrap().document().get(&"x".parse().unwrap()).unwrap().ty, s2_kv3::WireType::Array);
    }
}

#[test]
fn refusals_the_first_tests_missed() {
    let v = Version::V5;
    let anim = Value::Object(vec![
        ("group_data_block".into(), Value::Int(-2)),
        ("anim_data_block".into(), Value::Int(-1)),
        ("seqgroup_data_block".into(), Value::Int(-1)),
    ]);
    let f = file(vec![
        (FourCC::MVTX, vec![0; 36]),
        (FourCC::MIDX, vec![0; 6]),
        (FourCC::MDAT, mdat(v, MAT, &[])),
        (FourCC::CTRL, ctrl(v, vec![entry(0, 0, 1, 2)], vec![("embedded_animation", anim), phys(-1)])),
        (FourCC::DATA, data(v, 1)),
    ]);
    assert!(matches!(Model::parse(&f), Err(Error::BadBlockIndex { kind: RefKind::AnimGroup, index: -2, .. })));
    // An old-form tools block that is not TBUF.
    let mut g = old_form(v);
    let r = Resource::parse(&g).unwrap();
    let at = 16 + 12 * 2;
    assert_eq!(r.blocks()[2].kind, FourCC::TBUF);
    g[at..at + 4].copy_from_slice(b"MBUF");
    assert!(matches!(Model::parse(&g), Err(Error::BadBlockType { kind: RefKind::ToolsVbib, index: 2, .. })));
}

#[test]
fn an_edited_block_writes_its_strings_in_first_use_order() {
    let v = Version::V5;
    let mut d = s2_kv3::decode(&mdat(v, MAT, &[("near_00", "head", [0.0; 3])])).unwrap();
    let mut stored: Vec<String> = d.strings.iter().map(str::to_owned).collect();
    stored.reverse();
    d.strings = stored.into();
    let f = file(vec![
        (FourCC::MVTX, vec![0; 36]),
        (FourCC::MIDX, vec![0; 6]),
        (FourCC::MDAT, d.encode().unwrap()),
        (FourCC::CTRL, ctrl(v, vec![entry(0, 0, 1, 2)], vec![])),
        (FourCC::DATA, data(v, 1)),
    ]);
    let mut m = Model::parse(&f).unwrap();
    m.set_attachment("near_00", &AttachmentEdit { offset: Some([1.0; 3]), ..Default::default() }).unwrap();
    let g = m.to_bytes().unwrap();
    let mut out = block_doc(&g, 2);
    let written = Resource::parse(&g).unwrap().block(2).unwrap().to_vec();
    out.strings = s2_kv3::Strings::new();
    assert_eq!(out.encode().unwrap(), written);
}

#[cfg(feature = "mesh")]
#[test]
fn buffers_decode_and_rewrite_in_both_forms() {
    use crate::vbib::{Vbib, VbibAttribute, VbibBuffer, FLAG_RAW};
    use crate::{BufferAt, BufferList};
    for v in VERSIONS {
        // New form: entry buffers flagged meshopt; stored raw at full size, which the engine copies.
        let mut e0 = entry(0, 0, 1, 2);
        if let Value::Object(m) = &mut e0 {
            for k in ["m_vertexBuffers", "m_indexBuffers"] {
                if let Some((_, Value::Array(b))) = m.iter_mut().find(|(n, _)| n == k) {
                    if let Value::Object(f) = &mut b[0] {
                        f.iter_mut().find(|(n, _)| n == "m_bMeshoptCompressed").unwrap().1 = Value::Bool(true);
                        if k == "m_indexBuffers" {
                            f.retain(|(n, _)| n != "m_inputLayoutFields");
                        }
                    }
                }
            }
        }
        let f = file(vec![
            (FourCC::MVTX, (0..36).collect()),
            (FourCC::MIDX, vec![0, 0, 1, 0, 2, 0]),
            (FourCC::MDAT, mdat(v, MAT, &[])),
            (FourCC::CTRL, ctrl(v, vec![e0], vec![])),
            (FourCC::DATA, data(v, 1)),
        ]);
        let mut m = Model::parse(&f).unwrap();
        let infos = m.buffers().unwrap();
        assert_eq!(infos.len(), 2);
        assert!(infos[0].codec.vertex && !infos[1].codec.vertex && infos[0].layout.as_ref().unwrap().fits());
        let vb = BufferAt::List { mesh: 0, list: BufferList::Vertex, buffer: 0 };
        let ib = BufferAt::List { mesh: 0, list: BufferList::Index, buffer: 0 };
        let raw = m.decode_buffer(vb).unwrap();
        assert_eq!(raw, (0..36).collect::<Vec<u8>>());
        m.set_buffer(vb, &raw).unwrap();
        assert_eq!(m.to_bytes().unwrap(), f);
        // A longer buffer: the count in CTRL follows and the new bytes are meshopt-coded.
        let more: Vec<u8> = (0..120).map(|i| (i / 12) as u8).collect();
        m.set_buffer(vb, &more).unwrap();
        let tris: Vec<u8> = [0u16, 1, 2, 2, 1, 3, 3, 1, 4].iter().flat_map(|i| i.to_le_bytes()).collect();
        m.set_buffer(ib, &tris).unwrap();
        assert!(matches!(m.set_buffer(vb, &more[..7]), Err(Error::Buffer { .. })));
        let g = m.to_bytes().unwrap();
        let m2 = Model::parse(&g).unwrap();
        assert_eq!((m2.decode_buffer(vb).unwrap(), m2.decode_buffer(ib).unwrap()), (more.clone(), tris.clone()));
        assert!(m2.block(0).unwrap().len() < more.len() && m2.block(0).unwrap()[0] == 0xA1);
        assert_eq!(m2.mesh(0).unwrap().entry().vertex_buffers[0].element_count, 10);
        assert!(matches!(m2.decode_buffer(BufferAt::List { mesh: 0, list: BufferList::Tools, buffer: 0 }), Err(Error::NoBuffer(_))));
    }
    // Old form: an MBUF with a meshopt vertex buffer and a raw index buffer.
    let mut raw = [0u8; 56];
    raw[..8].copy_from_slice(b"POSITION");
    raw[36..40].copy_from_slice(&6u32.to_le_bytes());
    let verts: Vec<u8> = (0..480).map(|i| (i / 12) as u8).collect();
    let vbib = Vbib {
        vertex: vec![VbibBuffer {
            count: 40,
            size_field: 12,
            attributes: vec![VbibAttribute { raw }],
            data: crate::meshopt::encode_vertices(&verts[..], 12).unwrap_or_default(),
        }],
        index: vec![VbibBuffer { count: 3, size_field: 2 | FLAG_RAW, attributes: vec![], data: vec![0, 0, 1, 0, 2, 0] }],
    };
    let v = Version::V5;
    let mut f = Resource::parse(&old_form(v)).unwrap().to_buf();
    f.replace(1, vbib.to_bytes()).unwrap();
    let f = f.encode();
    let mut m = Model::parse(&f).unwrap();
    let at = BufferAt::Vbib { mesh: 0, index: false, buffer: 0 };
    assert_eq!(m.decode_buffer(at).unwrap(), verts);
    assert_eq!(m.decode_buffer(BufferAt::Vbib { mesh: 0, index: true, buffer: 0 }).unwrap(), [0, 0, 1, 0, 2, 0]);
    m.set_buffer(at, &verts).unwrap();
    assert_eq!(m.to_bytes().unwrap(), f);
    let changed: Vec<u8> = verts.iter().map(|b| b + 1).collect();
    m.set_buffer(at, &changed).unwrap();
    let g = m.to_bytes().unwrap();
    assert_eq!(Model::parse(&g).unwrap().decode_buffer(at).unwrap(), changed);
}
