use s2_kv3::{Path, Value, Version};
use s2_resource::rerl::{self, ExtRef};
use s2_resource::{FourCC, Resource};

use crate::testutil::{ctrl, data, doc, entry, file, mdat, old_form, phys, refs, two_meshes, MAT, SKIN};
use crate::{changed_leaves, AttachmentEdit, BufferList, Error, MeshForm, Model, Oddity, RefKind, Role};

const VERSIONS: [Version; 2] = [Version::V4, Version::V5];

fn mesh_blocks(version: Version) -> Vec<(FourCC, Vec<u8>)> {
    vec![(FourCC::MVTX, vec![0; 36]), (FourCC::MIDX, vec![0; 6]), (FourCC::MDAT, mdat(version, MAT, &[]))]
}

// A one-mesh model whose CTRL is `c`, with blocks 0..3 the mesh and PHYS at 3.
fn with_ctrl(version: Version, c: Vec<u8>) -> Vec<u8> {
    let mut b = mesh_blocks(version);
    b.push((FourCC::PHYS, doc(version, &Value::Object(vec![])).encode().unwrap()));
    b.extend([(FourCC::CTRL, c), (FourCC::RERL, refs()), (FourCC::DATA, data(version, 1))]);
    file(b)
}

#[test]
fn reads_the_block_map_of_a_new_form_model() {
    for v in VERSIONS {
        let f = two_meshes(v);
        let m = Model::parse(&f).unwrap();
        assert_eq!(m.mesh_count(), 2);
        let roles: Vec<Vec<Role>> = m.roles().to_vec();
        assert_eq!(roles[0], [Role::Buffer { mesh: 0, list: BufferList::Vertex, buffer: 0 }]);
        assert_eq!(roles[1], [Role::Buffer { mesh: 0, list: BufferList::Index, buffer: 0 }]);
        assert_eq!(roles[2], [Role::MeshData { mesh: 0 }]);
        assert_eq!(roles[5], [Role::MeshData { mesh: 1 }]);
        assert_eq!(roles[6..], [vec![Role::Physics], vec![Role::Ctrl], vec![Role::Refs], vec![Role::EditInfo], vec![Role::Data]]);
        assert!(m.oddities().is_empty(), "{:?}", m.oddities());
        let e = m.mesh(1).unwrap().entry().clone();
        assert_eq!((e.form, e.name.as_str(), e.mesh_index, e.data_block, e.morph_block, e.vbib_block), (MeshForm::New, "mesh1", 1, 5, -1, -1));
        assert_eq!((e.vertex_buffers[0].block, e.vertex_buffers[0].element_size, e.index_buffers[0].element_count), (3, 12, 3));
        assert_eq!(e.vertex_buffers[0].layout[0].semantic, "POSITION");
        assert_eq!(m.ctrl().unwrap().physics_block, Some(6));
        assert_eq!(m.to_bytes().unwrap(), f);
    }
}

#[test]
fn reads_the_old_form_and_its_buffer_blocks() {
    for v in VERSIONS {
        let f = old_form(v);
        let m = Model::parse(&f).unwrap();
        let e = m.mesh(0).unwrap().entry().clone();
        assert_eq!((e.form, e.name.as_str(), e.data_block, e.vbib_block, e.tools_vbib_block), (MeshForm::Old, "unnamed_1", 0, 1, 2));
        assert_eq!(m.roles()[1], [Role::Vbib { mesh: 0 }]);
        assert_eq!(m.roles()[2], [Role::ToolsVbib { mesh: 0 }]);
        assert!(m.oddities().is_empty());
        assert_eq!(m.to_bytes().unwrap(), f);
    }
}

#[test]
fn old_keys_override_new_ones_as_the_engine_reads_them() {
    let mut e = entry(0, 0, 1, 7);
    if let Value::Object(m) = &mut e {
        m.push(("data_block".into(), Value::Int(2)));
        m.push(("name".into(), Value::String("old".into())));
    }
    let f = with_ctrl(Version::V5, ctrl(Version::V5, vec![e], vec![phys(3)]));
    let m = Model::parse(&f).unwrap();
    let e = m.mesh(0).unwrap().entry();
    assert_eq!((e.form, e.data_block, e.name.as_str()), (MeshForm::Old, 2, "old"));
}

fn parse_err(f: &[u8]) -> Error {
    Model::parse(f).unwrap_err()
}

#[test]
fn refuses_what_the_engine_refuses() {
    let v = Version::V5;
    let c = |e, extra| with_ctrl(v, ctrl(v, vec![e], extra));
    assert!(matches!(parse_err(&c(entry(0, 0, 1, 9), vec![])), Error::BadBlockIndex { kind: RefKind::MeshData, mesh: Some(0), index: 9, count: 7 }));
    assert!(matches!(parse_err(&c(entry(0, 0, 1, -1), vec![])), Error::BadBlockIndex { kind: RefKind::MeshData, index: -1, .. }));
    assert!(matches!(parse_err(&c(entry(0, 0, 1, 1), vec![])), Error::BadBlockType { kind: RefKind::MeshData, index: 1, got: FourCC::MIDX, .. }));
    let mut morph = entry(0, 0, 1, 2);
    if let Value::Object(m) = &mut morph {
        m[3].1 = Value::Int(0);
    }
    assert!(matches!(parse_err(&c(morph, vec![])), Error::BadBlockType { kind: RefKind::Morph, index: 0, got: FourCC::MVTX, .. }));
    let mut vbib = entry(0, 0, 1, 2);
    if let Value::Object(m) = &mut vbib {
        m[7].1 = Value::Int(3);
    }
    assert!(matches!(parse_err(&c(vbib, vec![])), Error::BadBlockType { kind: RefKind::Vbib, got: FourCC::PHYS, .. }));
    let mut none = entry(0, 0, 1, 2);
    if let Value::Object(m) = &mut none {
        m[4].1 = Value::Array(vec![]);
    }
    assert!(matches!(parse_err(&c(none, vec![])), Error::MissingBuffers(0)));
    assert!(matches!(parse_err(&c(entry(0, 0, 1, 2), vec![phys(2)])), Error::BadBlockType { kind: RefKind::Physics, mesh: None, index: 2, .. }));
    assert!(matches!(parse_err(&c(entry(0, 0, 1, 2), vec![phys(-1)])), Error::BadBlockIndex { kind: RefKind::Physics, index: -1, .. }));
    let anim = |g, a, s| {
        (
            "embedded_animation",
            Value::Object(vec![
                ("group_data_block".into(), Value::Int(g)),
                ("anim_data_block".into(), Value::Int(a)),
                ("seqgroup_data_block".into(), Value::Int(s)),
            ]),
        )
    };
    assert!(matches!(parse_err(&c(entry(0, 0, 1, 2), vec![anim(-1, -1, 7)])), Error::BadBlockIndex { kind: RefKind::Sequences, index: 7, .. }));
    assert!(matches!(parse_err(&c(entry(0, 0, 1, 2), vec![anim(-1, 3, -1)])), Error::BadBlockType { kind: RefKind::Animation, index: 3, .. }));
    // All three -1 is no animation at all, which the engine accepts.
    let f = c(entry(0, 0, 1, 2), vec![anim(-1, -1, -1), phys(3)]);
    assert_eq!(Model::parse(&f).unwrap().ctrl().unwrap().animation.unwrap().anim_block, -1);
    let bad = |m: &mut Vec<(FourCC, Vec<u8>)>, i: usize| m[i].1 = vec![1, 2, 3];
    let mut b = mesh_blocks(v);
    bad(&mut b, 2);
    b.extend([(FourCC::CTRL, ctrl(v, vec![entry(0, 0, 1, 2)], vec![])), (FourCC::DATA, data(v, 1))]);
    assert!(matches!(parse_err(&file(b)), Error::Kv3 { index: 2, kind: FourCC::MDAT, .. }));
    let b = vec![(FourCC::CTRL, vec![0; 8]), (FourCC::DATA, data(v, 0))];
    assert!(matches!(parse_err(&file(b)), Error::Kv3 { index: 0, kind: FourCC::CTRL, .. }));
    assert!(matches!(parse_err(&file(vec![(FourCC::RED2, vec![])])), Error::NoData));
    let text = ctrl(v, vec![Value::String("x".into())], vec![]);
    assert!(matches!(parse_err(&with_ctrl(v, text)), Error::Ctrl { reason: "not a table", .. }));
}

#[test]
fn a_null_mdat_is_a_missing_data_block() {
    let v = Version::V5;
    let f = with_ctrl(v, ctrl(v, vec![entry(0, 0, 1, 2)], vec![phys(3)]));
    // Zero the MDAT's offset field: the table starts at 16, entry 2's offset at 16 + 24 + 4.
    let mut g = f.clone();
    g[44..48].copy_from_slice(&[0; 4]);
    assert!(Resource::parse(&g).unwrap().blocks()[2].is_null());
    assert!(matches!(parse_err(&g), Error::MissingBlock { kind: RefKind::MeshData, mesh: 0, index: 2 }));
}

#[test]
fn notes_what_the_engine_lets_through() {
    let v = Version::V5;
    // The vertex list points at the index block, and the PHYS block is not referenced.
    let f = with_ctrl(v, ctrl(v, vec![entry(0, 1, 1, 2)], vec![]));
    let m = Model::parse(&f).unwrap();
    for o in [
        Oddity::BufferBlock { mesh: 0, list: BufferList::Vertex, buffer: 0, index: 1, got: Some(FourCC::MIDX) },
        Oddity::Shared { index: 1 },
        Oddity::Unreferenced { index: 0, kind: FourCC::MVTX },
        Oddity::Unreferenced { index: 3, kind: FourCC::PHYS },
    ] {
        assert!(m.oddities().contains(&o), "{o:?} in {:?}", m.oddities());
    }
    assert_eq!(m.oddities().len(), 4);
    let f = with_ctrl(v, ctrl(v, vec![entry(0, 0, 40, 2)], vec![phys(3)]));
    let odd =
        [Oddity::BufferBlock { mesh: 0, list: BufferList::Index, buffer: 0, index: 40, got: None }, Oddity::Unreferenced { index: 1, kind: FourCC::MIDX }];
    assert_eq!(Model::parse(&f).unwrap().oddities(), odd);
}

// Two meshes, with these members of DATA given or taken out.
fn with_masks(v: Version, set: &[(&str, Option<Value>)]) -> Vec<u8> {
    let mut b = mesh_blocks(v);
    b.extend(mesh_blocks(v));
    let mut d = s2_kv3::decode(&data(v, 2)).unwrap().to_value();
    let Value::Object(m) = &mut d else { panic!("not a table") };
    for (key, value) in set {
        m.retain(|(k, _)| k != key);
        m.extend(value.clone().map(|x| (key.to_string(), x)));
    }
    b.extend([
        (FourCC::CTRL, ctrl(v, vec![entry(0, 0, 1, 2), entry(1, 3, 4, 5)], vec![])),
        (FourCC::RERL, refs()),
        (FourCC::DATA, doc(v, &d).encode().unwrap()),
    ]);
    file(b)
}

fn distances(v: &[f64]) -> Option<Value> {
    Some(Value::Array(v.iter().map(|d| Value::Double(*d)).collect()))
}

fn masks(v: &[u64]) -> Option<Value> {
    Some(Value::Array(v.iter().map(|m| Value::UInt(*m)).collect()))
}

const GROUP: &str = "m_refMeshGroupMasks";
const LOD: &str = "m_refLODGroupMasks";
const DEFAULT: &str = "m_nDefaultMeshGroupMask";

#[test]
fn notes_masks_the_engine_trips_over() {
    let no_groups = ("m_meshGroups", Some(Value::Array(vec![])));
    let zero = Some(Value::UInt(0));
    for v in VERSIONS {
        for (set, odd) in [
            (vec![], vec![]),
            (vec![(GROUP, None)], vec![Oddity::MeshGroupMasks { meshes: 2, masks: 0, groups: 1 }]),
            (vec![(GROUP, None), no_groups.clone()], vec![Oddity::MeshGroupMasks { meshes: 2, masks: 0, groups: 0 }]),
            (vec![(GROUP, masks(&[1]))], vec![Oddity::MeshGroupMasks { meshes: 2, masks: 1, groups: 1 }]),
            (vec![(LOD, None)], vec![Oddity::LodMasks { meshes: 2, masks: 0 }]),
            (vec![(LOD, masks(&[1]))], vec![Oddity::LodMasks { meshes: 2, masks: 1 }]),
            (vec![(LOD, masks(&[0, 0]))], vec![Oddity::NoLod]),
            // One hidden mesh is Valve's own practice.
            (vec![(LOD, masks(&[1, 0]))], vec![]),
            (vec![(DEFAULT, zero.clone())], vec![Oddity::NoDefaultGroups]),
            (vec![(DEFAULT, None)], vec![Oddity::NoDefaultGroups]),
            // Without body groups the default is not applied.
            (vec![(DEFAULT, zero.clone()), no_groups.clone()], vec![]),
            // A badly typed list does not silence the others' reports.
            (vec![(GROUP, None), ("m_lodGroupSwitchDistances", zero.clone())], vec![Oddity::MeshGroupMasks { meshes: 2, masks: 0, groups: 1 }]),
            (vec![(LOD, None), (GROUP, zero.clone())], vec![Oddity::LodMasks { meshes: 2, masks: 0 }]),
            (
                vec![(GROUP, None), (LOD, None), (DEFAULT, None)],
                vec![Oddity::MeshGroupMasks { meshes: 2, masks: 0, groups: 1 }, Oddity::LodMasks { meshes: 2, masks: 0 }, Oddity::NoDefaultGroups],
            ),
        ] {
            let f = with_masks(v, &set);
            assert_eq!(Model::parse(&f).unwrap().oddities(), odd, "{set:?}");
        }
        // A model of physics or animation alone needs none of them.
        let d = doc(v, &Value::Object(vec![("m_name".into(), Value::String("models/t/t.vmdl".into()))]));
        let f = file(vec![(FourCC::CTRL, ctrl(v, vec![], vec![])), (FourCC::DATA, d.encode().unwrap())]);
        assert_eq!(Model::parse(&f).unwrap().oddities(), []);
    }
}

#[test]
fn names_the_meshes_the_masks_hide() {
    let v = Version::V5;
    let none = Some(Value::Array(vec![]));
    for (set, hidden) in [
        (vec![], vec![]),
        (vec![(LOD, masks(&[1, 0]))], vec![1]),
        (vec![(GROUP, masks(&[0, 1]))], vec![0]),
        (vec![(LOD, masks(&[2, 1]))], vec![]),
        // Without switch distances the engine never leaves LOD 0.
        (vec![(LOD, masks(&[2, 1])), ("m_lodGroupSwitchDistances", none.clone())], vec![0]),
        // Nor with switch distances that are never passed, past the list's end, or behind a later, nearer switch.
        (vec![(LOD, masks(&[2, 1])), ("m_lodGroupSwitchDistances", distances(&[0.0]))], vec![0]),
        (vec![(LOD, masks(&[2, 1])), ("m_lodGroupSwitchDistances", distances(&[0.0, 0.0]))], vec![0]),
        (vec![(LOD, masks(&[4, 2])), ("m_lodGroupSwitchDistances", distances(&[0.0, 30.0]))], vec![0]),
        (vec![(LOD, masks(&[2, 4])), ("m_lodGroupSwitchDistances", distances(&[0.0, 30.0, 30.0]))], vec![0]),
        // The engine draws a mesh without a group mask in every group, and what it does without a LOD mask is not known.
        (vec![(GROUP, None), (LOD, None)], vec![]),
        (vec![(GROUP, masks(&[0, 0])), (LOD, masks(&[0, 0]))], vec![0, 1]),
    ] {
        assert_eq!(Model::parse(&with_masks(v, &set)).unwrap().undrawn_meshes().unwrap(), hidden, "{set:?}");
    }
}

#[test]
fn typed_views_read_the_model() {
    for v in VERSIONS {
        let f = two_meshes(v);
        let m = Model::parse(&f).unwrap();
        assert_eq!(m.name(), Some("models/t/t.vmdl"));
        let info = m.info().unwrap();
        assert_eq!((info.flags, info.eye_position), (0x80_0400, [0.0, 0.0, 64.0]));
        let bones = m.skeleton().unwrap();
        assert_eq!(bones.len(), 2);
        assert_eq!((bones[1].name.as_str(), bones[1].parent, bones[1].position, bones[1].flags, bones[1].sphere), ("head", 0, [0.0, 0.0, 60.0], 0x480, 2.0));
        let groups = m.material_groups().unwrap();
        assert_eq!((groups[1].name.as_str(), groups[1].materials.as_slice()), ("red", &[SKIN.to_owned()][..]));
        let body = m.body_groups().unwrap();
        assert_eq!((body.names, body.mesh_masks, body.default_mask), (vec!["body".to_owned()], vec![u64::MAX; 2], Some(u64::MAX)));
        assert_eq!(m.lods().unwrap().switch_distances, [0.0, 30.0]);
        assert_eq!(m.anim_graphs().unwrap()[0].graph, "animgraphs/t.vnmgraph");
        assert_eq!(m.nm_skeletons().unwrap(), ["models/t/t.vnmskel"]);
        assert_eq!(m.remapping().unwrap(), (vec![1, 0], vec![0, 0]));
        let mesh = m.mesh(0).unwrap();
        let so = mesh.scene_objects().unwrap();
        assert_eq!((so[0].min, so[0].max), ([-1.0, -1.0, 0.0], [1.0, 1.0, 2.0]));
        let dc = &so[0].draw_calls[0];
        assert_eq!((dc.material.as_str(), dc.index_count, dc.vertex_buffers.as_slice(), dc.index_buffer), (MAT, 3, &[0][..], 0));
        let sk = mesh.skeleton().unwrap();
        assert_eq!((sk.bones[1].parent.as_str(), sk.bones[1].size, sk.bone_weight_count), ("root", [2.0; 3], 4));
        let att = m.attachments().unwrap();
        assert_eq!(att.len(), 2);
        assert_eq!(
            (att[1].key.as_str(), att[1].influences[0].bone.as_str(), att[1].influences[0].offset, att[1].slots),
            ("near_00", "head", [-50.0, 20.0, 5.0], 3)
        );
        assert!(m.attachments_agree().unwrap());
        assert_eq!(mesh.morph_set(), Some(""));
    }
}

#[test]
fn skeleton_arrays_of_different_lengths_are_an_error() {
    let v = Version::V5;
    let f = two_meshes(v);
    let mut m = Model::parse(&f).unwrap();
    m.data.doc_mut().remove(&"m_modelSkeleton.m_boneSphere".parse().unwrap(), 0).unwrap();
    assert!(matches!(m.skeleton(), Err(Error::Field { path, .. }) if path == "m_modelSkeleton"));
}

fn doc_at(f: &[u8], i: usize) -> s2_kv3::Document {
    s2_kv3::decode(Resource::parse(f).unwrap().block(i).unwrap()).unwrap()
}

// Blocks other than `edited` keep their bytes.
fn others_kept(a: &[u8], b: &[u8], edited: &[usize]) {
    let (ra, rb) = (Resource::parse(a).unwrap(), Resource::parse(b).unwrap());
    assert_eq!(ra.blocks().len(), rb.blocks().len());
    for i in (0..ra.blocks().len()).filter(|i| !edited.contains(i)) {
        assert_eq!(ra.block(i), rb.block(i), "block {i}");
    }
}

fn p(s: &str) -> Path {
    s.parse().unwrap()
}

#[test]
fn moving_a_camera_attachment_changes_it_in_every_mesh_and_nothing_else() {
    for v in VERSIONS {
        let f = two_meshes(v);
        let mut m = Model::parse(&f).unwrap();
        let e = AttachmentEdit { offset: Some([-60.0, 25.0, 6.0]), rotation: Some([0.0, 0.0, 0.5, 0.5]), ..Default::default() };
        m.set_attachment("NEAR_00", &e).unwrap();
        let g = m.to_bytes().unwrap();
        others_kept(&f, &g, &[2, 5]);
        let want: Vec<Path> = (0..3)
            .map(|a| p(&format!("m_attachments[1].value.m_vInfluenceOffsets[0][{a}]")))
            .chain((2..4).map(|a| p(&format!("m_attachments[1].value.m_vInfluenceRotations[0][{a}]"))))
            .collect();
        for i in [2, 5] {
            let mut got = changed_leaves(&doc_at(&f, i), &doc_at(&g, i));
            got.sort_by_key(|p| p.to_string());
            let mut w = want.clone();
            w.sort_by_key(|p| p.to_string());
            assert_eq!(got, w);
        }
        let m2 = Model::parse(&g).unwrap();
        let near = m2.attachments().unwrap().into_iter().find(|a| a.key == "near_00").unwrap();
        assert_eq!((near.influences[0].offset, near.influences[0].rotation), ([-60.0, 25.0, 6.0], [0.0, 0.0, 0.5, 0.5]));
        assert!(m2.attachments_agree().unwrap());
        // Back to the stored values gives the file again.
        let mut m3 = Model::parse(&g).unwrap();
        m3.set_attachment("near_00", &AttachmentEdit { offset: Some([-50.0, 20.0, 5.0]), rotation: Some([0.0, 0.0, 0.0, 1.0]), ..Default::default() }).unwrap();
        assert_eq!(m3.to_bytes().unwrap(), f);
    }
}

#[test]
fn a_no_op_edit_gives_the_same_bytes() {
    for v in VERSIONS {
        let f = two_meshes(v);
        let mut m = Model::parse(&f).unwrap();
        m.set_attachment("standing_pivot", &AttachmentEdit { bone: Some("root".into()), offset: Some([0.0, 0.0, 60.0]), ..Default::default() }).unwrap();
        m.replace_material(MAT, MAT).unwrap();
        m.set_model_flags(0x80_0400).unwrap();
        m.set_bone_flags("head", 0x480).unwrap();
        assert_eq!(m.to_bytes().unwrap(), f);
    }
}

#[test]
fn adding_an_attachment_puts_it_in_every_mesh_in_the_saver_shape() {
    for v in VERSIONS {
        let f = two_meshes(v);
        let mut m = Model::parse(&f).unwrap();
        m.set_attachment("crouching_pivot", &AttachmentEdit { bone: Some("root".into()), offset: Some([0.0, 0.0, 40.0]), ..Default::default() }).unwrap();
        let g = m.to_bytes().unwrap();
        others_kept(&f, &g, &[2, 5]);
        let m2 = Model::parse(&g).unwrap();
        let a = m2.attachments().unwrap();
        assert_eq!(a.len(), 3);
        assert_eq!(
            (a[2].key.as_str(), a[2].name.as_str(), a[2].influences.len(), a[2].influences[0].bone.as_str(), a[2].influences[0].offset),
            ("crouching_pivot", "crouching_pivot", 1, "root", [0.0, 0.0, 40.0])
        );
        assert!(m2.attachments_agree().unwrap());
        // The new entry has the wire shape of its neighbours.
        let d = doc_at(&g, 2);
        let shape = |i: usize| d.leaves_at(&p(&format!("m_attachments[{i}]"))).unwrap().map(|(_, n)| (n.ty, n.flag)).collect::<Vec<_>>();
        assert_eq!(shape(2), shape(0));
    }
}

#[test]
fn the_first_attachment_of_a_mesh_without_any_uses_the_built_in_shape() {
    for v in VERSIONS {
        let f = old_form(v);
        let mut m = Model::parse(&f).unwrap();
        m.set_attachment("portrait_camera", &AttachmentEdit { bone: Some("head".into()), offset: Some([30.0, 0.0, 5.0]), ..Default::default() }).unwrap();
        let g = m.to_bytes().unwrap();
        let a = Model::parse(&g).unwrap().attachments().unwrap();
        assert_eq!((a.len(), a[0].influences[0].bone.as_str(), a[0].influences[0].offset, a[0].influences[0].weight), (1, "head", [30.0, 0.0, 5.0], 1.0));
        let made = doc_at(&g, 0);
        let built = doc_at(&two_meshes(v), 2);
        let shape = |d: &s2_kv3::Document| d.leaves_at(&p("m_attachments[0]")).unwrap().map(|(_, n)| (n.ty, n.flag)).collect::<Vec<_>>();
        assert_eq!(shape(&made), shape(&built));
        assert_eq!(made.get(&p("m_attachments")).unwrap().ty, s2_kv3::WireType::ArrayTypedByteLength);
    }
}

#[test]
fn attachment_edits_check_their_input_and_change_nothing_on_failure() {
    let f = two_meshes(Version::V5);
    let mut m = Model::parse(&f).unwrap();
    assert!(matches!(m.set_attachment("new_one", &AttachmentEdit::default()), Err(Error::NeedsBone(n)) if n == "new_one"));
    assert!(matches!(
        m.set_attachment("near_00", &AttachmentEdit { influence: 1, ..Default::default() }),
        Err(Error::Influence { influence: 1, count: 1, .. })
    ));
    assert!(matches!(m.set_attachment("near_00", &AttachmentEdit { bone: Some("tail".into()), ..Default::default() }), Err(Error::NoBone(b)) if b == "tail"));
    m.set_attachment("near_00", &AttachmentEdit { bone: Some("root".into()), ..Default::default() }).unwrap();
    assert_eq!(Model::parse(&m.to_bytes().unwrap()).unwrap().attachments().unwrap()[1].influences[0].bone, "root");
    let bare = file(vec![(FourCC::DATA, data(Version::V5, 0))]);
    let mut none = Model::parse(&bare).unwrap();
    assert!(matches!(none.set_attachment("x", &AttachmentEdit::default()), Err(Error::NoMeshes)));
}

#[test]
fn replacing_a_material_follows_through_groups_and_the_reference_list() {
    for v in VERSIONS {
        let f = two_meshes(v);
        let mut m = Model::parse(&f).unwrap();
        let new = "models/t/materials/body_gold.vmat";
        assert_eq!(m.replace_material(MAT, new).unwrap(), 3);
        let g = m.to_bytes().unwrap();
        others_kept(&f, &g, &[2, 5, 8, 10]);
        for i in [2, 5] {
            assert_eq!(changed_leaves(&doc_at(&f, i), &doc_at(&g, i)), [p("m_sceneObjects[0].m_drawCalls[0].m_material")]);
        }
        assert_eq!(changed_leaves(&doc_at(&f, 10), &doc_at(&g, 10)), [p("m_materialGroups[0].m_materials[0]")]);
        let m2 = Model::parse(&g).unwrap();
        assert_eq!(m2.mesh(1).unwrap().scene_objects().unwrap()[0].draw_calls[0].material, new);
        let names: Vec<String> = m2.refs().unwrap().into_iter().map(|r| r.name).collect();
        assert_eq!(names, ["animgraphs/t.vnmgraph", new, SKIN]);
        assert_eq!(m2.refs().unwrap()[1], ExtRef::named(new));
        // The flag that makes it a resource name stays.
        assert_eq!(doc_at(&g, 2).get(&p("m_sceneObjects[0].m_drawCalls[0].m_material")).unwrap().flag, Some(s2_kv3::Flag::Resource));
        assert!(matches!(m.replace_material("nope.vmat", new), Err(Error::NoMaterial(_))));
    }
}

#[test]
fn one_draw_call_keeps_the_old_material_referenced_while_used() {
    let f = two_meshes(Version::V5);
    let mut m = Model::parse(&f).unwrap();
    m.set_draw_material(0, 0, 0, "models/t/materials/x.vmat").unwrap();
    let g = m.to_bytes().unwrap();
    others_kept(&f, &g, &[2, 8]);
    let refs: Vec<String> = rerl::read(Resource::parse(&g).unwrap().block(8).unwrap()).unwrap().into_iter().map(|r| r.name).collect();
    assert_eq!(refs, ["animgraphs/t.vnmgraph", MAT, SKIN, "models/t/materials/x.vmat"]);
    assert!(matches!(m.set_draw_material(0, 0, 3, "a.vmat"), Err(Error::NoDrawCall { draw: 3, .. })));
    assert!(matches!(m.set_draw_material(5, 0, 0, "a.vmat"), Err(Error::NoDrawCall { mesh: 5, .. })));
}

#[test]
fn flag_edits_change_one_leaf() {
    let f = two_meshes(Version::V5);
    let mut m = Model::parse(&f).unwrap();
    m.set_bone_flags("head", 0x48_0488).unwrap();
    m.set_model_flags(0x80_0000).unwrap();
    let g = m.to_bytes().unwrap();
    others_kept(&f, &g, &[10]);
    assert_eq!(changed_leaves(&doc_at(&f, 10), &doc_at(&g, 10)), [p("m_modelInfo.m_nFlags"), p("m_modelSkeleton.m_nFlag[1]")]);
    let m2 = Model::parse(&g).unwrap();
    assert_eq!((m2.info().unwrap().flags, m2.skeleton().unwrap()[1].flags), (0x80_0000, 0x48_0488));
    assert!(matches!(m.set_bone_flags("tail", 0), Err(Error::NoBone(_))));
}

#[test]
fn changed_leaves_lists_both_sides() {
    let a = doc(Version::V5, &Value::Object(vec![("x".into(), Value::Int(1)), ("y".into(), Value::Int(2))]));
    let b = doc(Version::V5, &Value::Object(vec![("x".into(), Value::Int(1)), ("z".into(), Value::Int(2))]));
    assert_eq!(changed_leaves(&a, &b), [p("y"), p("z")]);
    assert!(changed_leaves(&a, &a).is_empty());
}
