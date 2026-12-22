//! Camera text problems, physics in CTRL's own version, buffer edits that keep draw calls in step and all or nothing,
//! and the cost of a model whose meshes share one old-layout block.

use s2_kv3::{Path, Value, Version};
use s2_resource::{FourCC, Resource};

use crate::testutil::{ctrl, data, doc, entry, file, mdat, refs, two_meshes, MAT};
use crate::{Error, Model};

#[test]
fn camera_names_survive_an_unreadable_key_value_text() {
    let f = two_meshes(Version::V5);
    let mut m = Model::parse(&f).unwrap();
    m.data.doc_mut().set_str(&Path::root().key("m_modelInfo").key("m_keyValueText"), "{ a = ").unwrap();
    let found = m.camera_attachments().unwrap();
    assert!(matches!(found.text_problem, Some(Error::KeyValueText(_))));
    let names: Vec<&str> = found.attachments.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["standing_pivot", "near_00"]);
}

#[test]
fn physics_is_added_in_ctrls_own_version() {
    // CTRL in v4 while the rest is v5: the new member must be what v4 writes.
    let v5 = Version::V5;
    let physics = doc(v5, &Value::Object(vec![("m_parts".into(), Value::Array(Vec::new()))])).encode().unwrap();
    let blocks = |with: bool| {
        let extra = if with { vec![crate::testutil::phys(6)] } else { vec![] };
        let mut b = vec![
            (FourCC::MVTX, vec![0; 36]),
            (FourCC::MIDX, vec![0, 0, 1, 0, 2, 0]),
            (FourCC::MDAT, mdat(v5, MAT, &[])),
            (FourCC::MVTX, vec![1; 36]),
            (FourCC::MIDX, vec![0, 0, 1, 0, 2, 0]),
            (FourCC::MDAT, mdat(v5, MAT, &[])),
        ];
        if with {
            b.push((FourCC::PHYS, physics.clone()));
        }
        b.extend([(FourCC::CTRL, ctrl(Version::V4, vec![entry(0, 0, 1, 2), entry(1, 3, 4, 5)], extra)), (FourCC::RERL, refs()), (FourCC::DATA, data(v5, 2))]);
        file(b)
    };
    let (without, with) = (blocks(false), blocks(true));
    let mut m = Model::parse(&without).unwrap();
    assert_eq!(m.set_physics(physics.clone()).unwrap(), 6);
    let out = m.to_bytes().unwrap();
    let ctrl_of = |f: &[u8]| s2_kv3::decode(Resource::parse(f).unwrap().block(7).unwrap()).unwrap();
    assert_eq!(ctrl_of(&out).root, ctrl_of(&with).root);
    assert_eq!(out, with);
}

#[cfg(feature = "mesh")]
fn indices(ix: &[u16]) -> Vec<u8> {
    ix.iter().flat_map(|i| i.to_le_bytes()).collect()
}

#[cfg(feature = "mesh")]
fn draw(m: &Model<'_>, mesh: usize) -> crate::DrawCall {
    m.mesh(mesh).unwrap().scene_objects().unwrap().remove(0).draw_calls.remove(0)
}

#[cfg(feature = "mesh")]
#[test]
fn a_new_element_count_reaches_the_draw_calls_or_is_refused() {
    use crate::{BufferAt, BufferList};
    let f = two_meshes(Version::V5);
    let vb = BufferAt::List { mesh: 0, list: BufferList::Vertex, buffer: 0 };
    let ib = BufferAt::List { mesh: 0, list: BufferList::Index, buffer: 0 };
    let mut m = Model::parse(&f).unwrap();
    // Six vertices and six indices: both draw-call counts follow, as do the descriptions.
    m.set_buffer(vb, &[7; 72]).unwrap();
    m.set_buffer(ib, &indices(&[0, 1, 2, 3, 4, 5])).unwrap();
    let g = m.to_bytes().unwrap();
    let m2 = Model::parse(&g).unwrap();
    let dc = draw(&m2, 0);
    assert_eq!((dc.vertex_count, dc.index_count), (6, 6));
    assert_eq!((m2.decode_buffer(vb).unwrap().len(), m2.decode_buffer(ib).unwrap().len()), (72, 12));
    m2.check_draw_calls(0).unwrap();
    // The other mesh is untouched.
    assert_eq!((draw(&m2, 1).vertex_count, draw(&m2, 1).index_count), (3, 3));
    // An index past the vertex buffer is refused, and so is a vertex buffer too small for the indices.
    let mut e = Model::parse(&g).unwrap();
    assert!(matches!(e.set_buffer(ib, &indices(&[0, 1, 6])), Err(Error::DrawCall { mesh: 0, .. })));
    assert!(matches!(e.set_buffer(vb, &[7; 60]), Err(Error::DrawCall { mesh: 0, .. })));
    assert_eq!(e.to_bytes().unwrap(), g);
    // A draw call that draws part of the buffer makes a new count ambiguous.
    let at = e.meshes[0].mdat;
    let path = Path::root().key("m_sceneObjects").index(0).key("m_drawCalls").index(0).key("m_nIndexCount");
    e.mdats[at].doc_mut().set_number(&path, s2_kv3::Number::Int(3)).unwrap();
    assert!(matches!(e.set_buffer(ib, &indices(&[0, 1, 2])), Err(Error::DrawCall { .. })));
    // The same count with new indices is checked and kept.
    e.set_buffer(ib, &indices(&[5, 4, 3, 0, 1, 2])).unwrap();
    assert_eq!(draw(&e, 0).index_count, 3);
}

#[cfg(feature = "mesh")]
#[test]
fn meshes_sharing_one_old_layout_block_cost_one_read() {
    use std::time::{Duration, Instant};

    use crate::vbib::{Vbib, VbibBuffer, FLAG_RAW};
    use crate::BufferAt;
    let v = Version::V5;
    // The reviewer's shape: one large MBUF, listed by 2,001 meshes.
    let vertex = VbibBuffer { count: 1 << 18, size_field: 4 | FLAG_RAW, attributes: vec![], data: vec![3; 1 << 20] };
    let index = VbibBuffer { count: 3, size_field: 2 | FLAG_RAW, attributes: vec![], data: indices(&[0, 1, 2]) };
    let mbuf = Vbib { vertex: vec![vertex], index: vec![index] }.to_bytes();
    let n = 2001;
    let e = |m: usize| {
        Value::Object(vec![
            ("name".into(), Value::String(format!("m{m}"))),
            ("mesh_index".into(), Value::Int(m as i64)),
            ("data_block".into(), Value::Int(0)),
            ("vbib_block".into(), Value::Int(1)),
            ("morph_block".into(), Value::Int(-1)),
            ("tools_vb_block".into(), Value::Int(-1)),
        ])
    };
    let c = doc(v, &Value::Object(vec![("embedded_meshes".into(), Value::Array((0..n).map(e).collect()))])).encode().unwrap();
    let f = file(vec![(FourCC::MDAT, mdat(v, MAT, &[])), (FourCC::MBUF, mbuf), (FourCC::CTRL, c), (FourCC::DATA, data(v, 1))]);
    let m = Model::parse(&f).unwrap();
    let start = Instant::now();
    assert_eq!(m.buffers().unwrap().len(), 2 * n);
    assert_eq!(m.decode_buffer(BufferAt::Vbib { mesh: 1500, index: false, buffer: 0 }).unwrap().len(), 1 << 20);
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    // A tight budget stops the listing instead of running on.
    let mut t = m.clone();
    t.heap_left = 100_000;
    assert!(matches!(t.buffers(), Err(Error::TooLarge { limit: 100_000, .. })));
    assert!(t.decode_buffer(BufferAt::Vbib { mesh: 7, index: true, buffer: 0 }).is_ok());
}

// An old-layout model whose MBUF lists vertex buffer 0 and three more that read its bytes again.
#[cfg(feature = "mesh")]
fn overlapping(version: Version) -> Vec<u8> {
    use crate::vbib::{Vbib, VbibBuffer, FLAG_RAW};
    let vb = |data: Vec<u8>| VbibBuffer { count: (data.len() / 4) as u32, size_field: 4 | FLAG_RAW, attributes: vec![], data };
    let index = VbibBuffer { count: 3, size_field: 2 | FLAG_RAW, attributes: vec![], data: indices(&[0, 1, 2]) };
    let mut mbuf = Vbib { vertex: vec![vb(vec![1; 1000]), vb(vec![]), vb(vec![]), vb(vec![])], index: vec![index] }.to_bytes();
    let at = |mbuf: &[u8], h: usize| h + 16 + u32::from_le_bytes(mbuf[h + 16..h + 20].try_into().unwrap()) as usize;
    let first = at(&mbuf, 16);
    for k in 1..4 {
        let h = 16 + 24 * k;
        mbuf[h + 16..h + 20].copy_from_slice(&((first - (h + 16)) as u32).to_le_bytes());
        mbuf[h + 20..h + 24].copy_from_slice(&1000u32.to_le_bytes());
    }
    let mut f = Resource::parse(&crate::testutil::old_form(version)).unwrap().to_buf();
    f.replace(1, mbuf).unwrap();
    f.encode()
}

#[cfg(feature = "mesh")]
#[test]
fn a_buffer_edit_that_fails_to_store_leaves_the_model_unchanged() {
    use crate::BufferAt;
    let mut f = overlapping(Version::V5);
    // The draw call draws the whole first vertex buffer.
    let mut m = Model::parse(&f).unwrap();
    let path = Path::root().key("m_sceneObjects").index(0).key("m_drawCalls").index(0).key("m_nVertexCount");
    let at = m.meshes[0].mdat;
    m.mdats[at].doc_mut().set_number(&path, s2_kv3::Number::Int(250)).unwrap();
    f = m.to_bytes().unwrap();
    let mut m = Model::parse(&f).unwrap();
    let vb = BufferAt::Vbib { mesh: 0, index: false, buffer: 0 };
    let before = m.clone().to_bytes().unwrap();
    let r = m.set_buffer(vb, &[9; 1200]);
    assert!(matches!(r, Err(Error::Vbib { .. })), "{r:?}");
    assert!(m.to_bytes().unwrap() == before, "the model changed");
    assert_eq!(draw(&m, 0).vertex_count, 250);
}

// An old-layout model: two raw vertex buffers of `n` elements and one index buffer; the draw call binds `bound` of them.
#[cfg(feature = "mesh")]
fn old_model(n: usize, bound: &[u64]) -> Vec<u8> {
    use crate::vbib::{Vbib, VbibBuffer, FLAG_RAW};
    let vb = |fill: u8| VbibBuffer { count: n as u32, size_field: 4 | FLAG_RAW, attributes: vec![], data: vec![fill; 4 * n] };
    let index = VbibBuffer { count: 3, size_field: 2 | FLAG_RAW, attributes: vec![], data: indices(&[0, 1, 2]) };
    let mbuf = Vbib { vertex: vec![vb(1), vb(2)], index: vec![index] }.to_bytes();
    let mut f = Resource::parse(&crate::testutil::old_form(Version::V5)).unwrap().to_buf();
    f.replace(1, mbuf).unwrap();
    let bytes = f.encode();
    let mut m = Model::parse(&bytes).unwrap();
    let at = m.meshes[0].mdat;
    let base = Path::root().key("m_sceneObjects").index(0).key("m_drawCalls").index(0);
    m.mdats[at].doc_mut().set_number(&base.clone().key("m_nVertexCount"), s2_kv3::Number::Int(n as i64)).unwrap();
    let list = base.key("m_vertexBuffers");
    for &h in &bound[1..] {
        let v = Value::Object(vec![("m_hBuffer".into(), Value::UInt(h)), ("m_nBindOffsetBytes".into(), Value::UInt(0))]);
        let node = s2_kv3::Node::from_value(&v, m.mdats[at].doc.header.version).unwrap();
        m.mdats[at].doc_mut().push(&list, node).unwrap();
    }
    m.to_bytes().unwrap()
}

#[cfg(feature = "mesh")]
#[test]
fn a_new_count_on_an_old_form_mesh_reaches_its_draw_call() {
    use crate::BufferAt;
    let f = old_model(3, &[0]);
    let vb = BufferAt::Vbib { mesh: 0, index: false, buffer: 0 };
    let mut m = Model::parse(&f).unwrap();
    m.set_buffer(vb, &[5; 20]).unwrap();
    let g = m.to_bytes().unwrap();
    let m2 = Model::parse(&g).unwrap();
    assert_eq!((draw(&m2, 0).vertex_count, m2.decode_buffer(vb).unwrap().len()), (5, 20));
    assert_eq!(m2.buffers().unwrap().iter().find(|b| b.at == vb).map(|b| b.count), Some(5));
    m2.check_draw_calls(0).unwrap();
}

#[cfg(feature = "mesh")]
#[test]
fn growing_one_of_several_bound_vertex_buffers_is_refused() {
    use crate::BufferAt;
    let f = old_model(4, &[0, 1]);
    let (a, b) = (BufferAt::Vbib { mesh: 0, index: false, buffer: 0 }, BufferAt::Vbib { mesh: 0, index: false, buffer: 1 });
    let mut m = Model::parse(&f).unwrap();
    // The other buffer has 4 elements, so the draw call could not draw 5.
    assert!(matches!(m.set_buffer(a, &[5; 20]), Err(Error::DrawCall { mesh: 0, .. })));
    assert!(matches!(m.set_buffer(b, &[5; 20]), Err(Error::DrawCall { mesh: 0, .. })));
    assert!(m.to_bytes().unwrap() == f, "the model changed");
    // A smaller count that still holds the indices is fine; the other buffer keeps its elements.
    m.set_buffer(a, &[9; 12]).unwrap();
    assert_eq!(draw(&m, 0).vertex_count, 3);
}

fn pivot(offset: [f32; 3]) -> crate::Attachment {
    crate::Attachment {
        key: "standing_pivot".into(),
        name: "standing_pivot".into(),
        influences: vec![crate::Influence { bone: "head".into(), offset, rotation: [0.0, 0.0, 0.0, 1.0], weight: 1.0, root_transform: false }],
        slots: 3,
        ignore_rotation: false,
    }
}

#[test]
fn put_attachment_writes_one_value_into_meshes_that_disagree() {
    for v in [Version::V4, Version::V5] {
        let f = two_meshes(v);
        let mut m = Model::parse(&f).unwrap();
        // Mesh 1 alone moved: set_attachment refuses, put_attachment makes both carry the given value.
        m.mdats[1].doc_mut().set_number(&"m_attachments[0].value.m_vInfluenceOffsets[0][2]".parse().unwrap(), s2_kv3::Number::Double(99.0)).unwrap();
        assert!(matches!(m.set_attachment("standing_pivot", &crate::AttachmentEdit::default()), Err(Error::AttachmentsDisagree(_))));
        let a = pivot([1.0, 2.0, 3.0]);
        m.put_attachment(&a).unwrap();
        for mesh in m.meshes() {
            let got = mesh.attachments().unwrap();
            assert_eq!(got[0], a);
            assert_eq!(got[1].key, "near_00");
        }
        assert!(m.attachments_agree().unwrap());
        // Putting back what the game file has gives the file again.
        let orig = Model::parse(&f).unwrap().attachments().unwrap();
        for a in &orig {
            m.put_attachment(a).unwrap();
        }
        assert_eq!(m.to_bytes().unwrap(), f);
    }
}

#[test]
fn put_attachment_adds_where_missing_and_checks_its_input() {
    let f = two_meshes(Version::V5);
    let mut m = Model::parse(&f).unwrap();
    let mut a = pivot([0.0; 3]);
    a.key = "portrait_camera".into();
    a.name = "portrait_camera".into();
    a.influences.push(crate::Influence { bone: "root".into(), offset: [1.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], weight: 0.5, root_transform: true });
    a.influences[0].weight = 0.5;
    a.ignore_rotation = true;
    m.put_attachment(&a).unwrap();
    let out = m.to_bytes().unwrap();
    let back = Model::parse(&out).unwrap();
    for mesh in back.meshes() {
        let got = mesh.attachments().unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!(got[2], a);
    }
    let before = Model::parse(&f).unwrap();
    assert_eq!(
        back.meshes().map(|x| x.attachments().unwrap()[..2].to_vec()).collect::<Vec<_>>(),
        before.meshes().map(|x| x.attachments().unwrap()).collect::<Vec<_>>()
    );
    // Bad input changes nothing.
    let mut m = Model::parse(&f).unwrap();
    let mut b = pivot([0.0; 3]);
    b.influences[0].bone = "nope".into();
    assert!(matches!(m.put_attachment(&b), Err(Error::NoBone(_))));
    let mut c = pivot([0.0; 3]);
    c.influences = vec![c.influences[0].clone(); 4];
    assert!(matches!(m.put_attachment(&c), Err(Error::Influence { .. })));
    c.influences.clear();
    assert!(matches!(m.put_attachment(&c), Err(Error::Influence { .. })));
    assert_eq!(m.to_bytes().unwrap(), f);
}

#[test]
fn put_attachment_adds_where_the_other_meshes_have_it() {
    let f = two_meshes(Version::V5);
    let mut m = Model::parse(&f).unwrap();
    // Mesh 1 lacks the first attachment: it comes back first, not after near_00.
    m.mdats[1].doc_mut().remove(&"m_attachments".parse().unwrap(), 0).unwrap();
    let a = pivot([0.0, 0.0, 60.0]);
    m.put_attachment(&a).unwrap();
    for mesh in m.meshes() {
        let keys: Vec<String> = mesh.attachments().unwrap().into_iter().map(|x| x.key).collect();
        assert_eq!(keys, ["standing_pivot", "near_00"]);
    }
}

// Both meshes and the model skeleton without bones.
fn boneless(m: &mut Model<'_>) {
    use s2_kv3::{Node, Val, WireType};
    let empty = || Node::new(WireType::Array, Val::Array(Vec::new()));
    for k in ["m_boneName", "m_nParent", "m_boneSphere", "m_nFlag", "m_bonePosParent", "m_boneRotParent", "m_boneScaleParent"] {
        let p: Path = format!("m_modelSkeleton.{k}").parse().unwrap();
        *crate::kv::node_mut(&mut m.data.doc_mut().root, &p).unwrap() = empty();
    }
    for b in &mut m.mdats {
        *crate::kv::node_mut(&mut b.doc_mut().root, &"m_skeleton.m_bones".parse().unwrap()).unwrap() = empty();
    }
}

#[test]
fn put_attachment_on_a_model_without_bones_takes_no_bone_or_a_stored_one() {
    let f = two_meshes(Version::V5);
    let mut m = Model::parse(&f).unwrap();
    boneless(&mut m);
    assert!(m.skeleton().unwrap().is_empty());
    // Game files without bones name "" (638 influences) or the bone their own copy names ("root", 3).
    let mut a = pivot([0.0; 3]);
    a.influences[0].bone = "nope".into();
    assert!(matches!(m.put_attachment(&a), Err(Error::NoBone(_))));
    a.influences[0].bone = "root".into();
    m.put_attachment(&a).unwrap();
    a.influences[0].bone = String::new();
    m.put_attachment(&a).unwrap();
    let mut b = pivot([0.0; 3]);
    b.key = "new_one".into();
    b.name = "new_one".into();
    b.influences[0].bone = "root".into();
    assert!(matches!(m.put_attachment(&b), Err(Error::NoBone(_))));
    b.influences[0].bone = String::new();
    m.put_attachment(&b).unwrap();
}
