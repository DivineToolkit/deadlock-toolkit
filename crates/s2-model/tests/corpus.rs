//! Every model of the installed game's two archives: block map, typed views, and edits.
//!
//! cargo test -p s2-model --release --test corpus -- --ignored --nocapture

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::collections::BTreeMap;
use std::time::Instant;

use s2_kv3::{Document, Path, Value};
use s2_model::{changed_leaves, AttachmentEdit, MeshForm, Model};
use s2_resource::{FourCC, Resource};
use s2_testkit::{Corpus, Filter, Item, Report};

#[derive(Default)]
struct Gate {
    parse: Report,
    same: Report,
    views: Report,
    noop: Report,
    edits: Report,
    phys: Report,
    /// Meshes the masks always hide.
    hidden: Vec<String>,
    n: BTreeMap<String, usize>,
}

impl Gate {
    fn count(&mut self, key: impl Into<String>, by: usize) {
        *self.n.entry(key.into()).or_default() += by;
    }
}

fn block_doc(bytes: &[u8], i: usize) -> Document {
    s2_kv3::decode(Resource::parse(bytes).unwrap().block(i).unwrap()).unwrap()
}

fn bucket(n: usize) -> &'static str {
    match n {
        0 => "0",
        1 => "1",
        2..=4 => "2-4",
        5..=16 => "5-16",
        17..=64 => "17-64",
        65..=128 => "65-128",
        _ => "129+",
    }
}

// Task 1: the block map, the engine's checks and byte-identical rebuild.
fn block_map(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    if !m.oddities().is_empty() {
        return g.parse.fail("oddity", item.path, &format!("{:?}", m.oddities()));
    }
    g.parse.pass("vmdl_c");
    for (i, b) in m.resource().blocks().iter().enumerate() {
        g.count(format!("blocks {} referenced {}", b.kind, !m.roles()[i].is_empty()), 1);
    }
    g.count(format!("meshes per file {}", bucket(m.mesh_count())), 1);
    for mesh in m.undrawn_meshes().unwrap() {
        g.hidden.push(format!("{} {}", item.path, m.mesh(mesh).unwrap().entry().name));
    }
    if m.ctrl().is_none() {
        g.count("files without CTRL", 1);
    }
    let mut old = false;
    for mesh in m.meshes() {
        let form = mesh.entry().form;
        old |= form == MeshForm::Old;
        g.count(format!("mesh form {form:?}"), 1);
        g.count(format!("mesh form {form:?} with a morph texture name {}", !mesh.entry().morph_texture.is_empty()), 1);
    }
    g.count(format!("files with old-form meshes {old}"), 1);
    // Every KV3 block of the map re-encodes to its own bytes, so an edited block differs only where it was edited.
    let res = m.resource();
    for (i, b) in res.blocks().iter().enumerate().filter(|(_, b)| [FourCC::DATA, FourCC::CTRL, FourCC::MDAT].contains(&b.kind)) {
        let bytes = res.block(i).unwrap();
        let same = s2_kv3::decode(bytes).and_then(|d| d.encode()).is_ok_and(|e| e == bytes);
        g.count(format!("re-encoded {} identical {same}", b.kind), 1);
        let fresh = s2_kv3::decode(bytes).and_then(|mut d| {
            d.strings = s2_kv3::Strings::new();
            d.encode()
        });
        g.count(format!("re-encoded {} with strings in first-use order identical {}", b.kind, fresh.is_ok_and(|e| e == bytes)), 1);
    }
    match m.to_bytes() {
        Ok(b) if b == item.bytes => g.same.pass("vmdl_c"),
        Ok(_) => g.same.fail("vmdl_c", item.path, "bytes differ"),
        Err(e) => g.same.fail("vmdl_c", item.path, &e.to_string()),
    }
}

// Task 2: every typed view reads, agrees with the plain values, and the counts the trace gives hold.
fn views(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    let plain = m.data_document().to_value();
    let r: Result<(), String> = (|| {
        let e = |e: s2_model::Error| e.to_string();
        if m.name() != plain.get("m_name").and_then(Value::as_str) {
            return Err("name differs from the plain value".into());
        }
        let info = m.info().map_err(e)?;
        if Some(info.flags) != plain.get("m_modelInfo").and_then(|i| i.get("m_nFlags")).and_then(Value::as_u64) {
            return Err("flags differ from the plain value".into());
        }
        g.count(format!("flag 0x800000 {}", info.flags & 0x80_0000 != 0), 1);
        g.count(format!("flag 0x400 {}", info.flags & 0x400 != 0), 1);
        g.count(format!("key-value text {}", !info.key_value_text.is_empty()), 1);
        let bones = m.skeleton().map_err(e)?;
        let plain_bones = plain.get("m_modelSkeleton").and_then(|s| s.get("m_boneName")).and_then(Value::as_array).map_or(0, <[Value]>::len);
        if bones.len() != plain_bones {
            return Err("bone count differs".into());
        }
        if bones.iter().any(|b| b.parent < -1 || b.parent >= bones.len() as i32) {
            return Err("a bone's parent is outside the skeleton".into());
        }
        g.count(format!("models with bones {}", !bones.is_empty()), 1);
        g.count(format!("models with over 256 bones {}", bones.len() > 256), 1);
        let groups = m.material_groups().map_err(e)?;
        g.count(format!("material groups {}", !groups.is_empty()), 1);
        let body = m.body_groups().map_err(e)?;
        g.count(format!("mesh groups {}", !body.names.is_empty()), 1);
        if body.mesh_masks.len() != m.mesh_count() && m.ctrl().is_some() {
            g.count("mesh group masks not one per mesh", 1);
        }
        let lods = m.lods().map_err(e)?;
        g.count(format!("lod switch distances {}", !lods.switch_distances.is_empty()), 1);
        g.count(format!("ref meshes {}", !m.ref_meshes().map_err(e)?.is_empty()), 1);
        g.count(format!("anim graphs {}", !m.anim_graphs().map_err(e)?.is_empty()), 1);
        g.count(format!("nm skeletons {}", !m.nm_skeletons().map_err(e)?.is_empty()), 1);
        m.remapping().map_err(e)?;
        let mut mdat_materials = 0;
        for mesh in m.meshes() {
            let objects = mesh.scene_objects().map_err(e)?;
            g.count(format!("scene objects per mesh {}", objects.len()), 1);
            for o in &objects {
                if o.draw_calls.iter().any(|d| d.primitive != "RENDER_PRIM_TRIANGLES") {
                    g.count("draw calls not triangle lists", 1);
                }
                mdat_materials += o.draw_calls.len();
            }
            let sk = mesh.skeleton().map_err(e)?;
            if sk.bones.iter().any(|b| !b.parent.is_empty() && !sk.bones.iter().any(|p| p.name == b.parent)) {
                g.count("mesh bones with a parent outside the mesh skeleton", 1);
            }
            let atts = mesh.attachments().map_err(e)?;
            g.count("attachments", atts.len());
            if atts.iter().any(|a| a.key != a.name) {
                g.count("attachments whose key is not their name", 1);
            }
        }
        g.count("draw calls", mdat_materials);
        if m.mesh_count() > 1 {
            g.count(format!("multi-mesh files with the same attachments everywhere {}", m.attachments_agree().map_err(e)?), 1);
        }
        // Camera names: the engine's set, then the model's own scene and tool cameras.
        let found = m.camera_attachments().map_err(e)?;
        if let Some(p) = &found.text_problem {
            return Err(format!("key-value text: {p}"));
        }
        let cams = found.attachments;
        let have: Vec<String> = m.attachments().map_err(e)?.into_iter().map(|a| a.key.to_ascii_lowercase()).collect();
        for c in &cams {
            for u in &c.uses {
                let kind = match u {
                    s2_model::CameraUse::Pivot => "pivot".to_owned(),
                    s2_model::CameraUse::PoseSet { set, .. } => format!("pose set {set}"),
                    s2_model::CameraUse::Portrait => "portrait".to_owned(),
                    s2_model::CameraUse::Scene { .. } => format!("scene {}", c.name),
                    s2_model::CameraUse::Tool => format!("tool {}", c.name),
                    _ => "other".to_owned(),
                };
                g.count(format!("camera use {kind} present {}", c.present), 1);
            }
        }
        // The app's prefix rule, against the names cameras read.
        for h in have.iter().filter(|h| ["near_", "far_", "gunaim_", "portrait_camera"].iter().any(|p| h.starts_with(p))) {
            g.count(format!("prefix-rule attachment read by a camera {}", cams.iter().any(|c| c.name.eq_ignore_ascii_case(h))), 1);
        }
        let hero = item.path.starts_with("models/heroes");
        if hero {
            let names: Vec<String> = m.attachments().map_err(e)?.into_iter().map(|a| a.key).collect();
            for want in ["standing_pivot", "crouching_pivot", "near_00", "portrait_camera"] {
                g.count(format!("hero files with {want} {}", names.iter().any(|n| n == want)), 1);
            }
        }
        Ok(())
    })();
    match r {
        Ok(()) => g.views.pass("vmdl_c"),
        Err(why) => g.views.fail("vmdl_c", item.path, &why),
    }
}

// Task 3, part one: an edit that writes the stored values back gives the file again.
fn no_op(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    let r: Result<bool, s2_model::Error> = (|| {
        let mut e = m.clone();
        let mut touched = false;
        if let Some(a) = m.attachments()?.first() {
            let i = &a.influences[0];
            e.set_attachment(
                &a.key,
                &AttachmentEdit { influence: 0, bone: Some(i.bone.clone()), offset: Some(i.offset), rotation: Some(i.rotation), ..Default::default() },
            )?;
            touched = true;
        }
        let materials: std::collections::BTreeSet<String> =
            m.meshes().flat_map(|x| x.scene_objects().unwrap()).flat_map(|o| o.draw_calls).map(|d| d.material).collect();
        for mat in &materials {
            e.replace_material(mat, mat)?;
            touched = true;
        }
        e.set_model_flags(m.info()?.flags)?;
        if let Some(b) = m.skeleton()?.first() {
            e.set_bone_flags(&b.name, b.flags)?;
        }
        if e.to_bytes()? != item.bytes {
            return Err(s2_model::Error::NoMaterial("bytes differ".into()));
        }
        Ok(touched)
    })();
    match r {
        Ok(t) => {
            g.noop.pass("vmdl_c");
            g.count(format!("no-op edits touching attachments or materials {t}"), 1);
        }
        Err(e) => g.noop.fail("vmdl_c", item.path, &e.to_string()),
    }
}

fn sorted(mut v: Vec<Path>) -> Vec<String> {
    let mut s: Vec<String> = v.drain(..).map(|p| p.to_string()).collect();
    s.sort();
    s
}

// Task 3, part two, on every hero model: real edits change only their leaves and their inverses give the file back.
fn real_edits(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    let r: Result<(), String> = (|| {
        let err = |e: s2_model::Error| e.to_string();
        let mut e = m.clone();
        let mut want: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        let mdats: Vec<usize> = m.meshes().map(|x| x.block()).collect();
        let atts = m.attachments().map_err(err)?;
        let cam = atts.iter().position(|a| a.key == "near_00").or(if atts.is_empty() { None } else { Some(0) });
        if let Some(i) = cam {
            let a = &atts[i];
            let mut o = a.influences[0].offset;
            o[0] += 1.0;
            e.set_attachment(&a.key.to_ascii_uppercase(), &AttachmentEdit { offset: Some(o), ..Default::default() }).map_err(err)?;
            for &b in &mdats {
                let at = m.meshes().find(|x| x.block() == b).unwrap().attachments().unwrap().iter().position(|x| x.key == a.key).unwrap();
                want.entry(b).or_default().push(format!("m_attachments[{at}].value.m_vInfluenceOffsets[0][0]"));
            }
        }
        let first = m.meshes().next().and_then(|x| x.scene_objects().ok()?.first()?.draw_calls.first().map(|d| d.material.clone()));
        let new_mat = "materials/dev/s2_model_test.vmat";
        if let Some(mat) = &first {
            e.replace_material(mat, new_mat).map_err(err)?;
            for mesh in m.meshes() {
                for (o, so) in mesh.scene_objects().unwrap().iter().enumerate() {
                    for (d, dc) in so.draw_calls.iter().enumerate() {
                        if dc.material.eq_ignore_ascii_case(mat) {
                            want.entry(mesh.block()).or_default().push(format!("m_sceneObjects[{o}].m_drawCalls[{d}].m_material"));
                        }
                    }
                }
            }
            for (gi, grp) in m.material_groups().map_err(err)?.iter().enumerate() {
                for (k, x) in grp.materials.iter().enumerate() {
                    if x.eq_ignore_ascii_case(mat) {
                        want.entry(m.resource().find(FourCC::DATA).unwrap().0).or_default().push(format!("m_materialGroups[{gi}].m_materials[{k}]"));
                    }
                }
            }
        }
        let data = m.resource().find(FourCC::DATA).unwrap().0;
        let bones = m.skeleton().map_err(err)?;
        if let Some(b) = bones.first() {
            e.set_bone_flags(&b.name, b.flags ^ 0x8).map_err(err)?;
            want.entry(data).or_default().push("m_modelSkeleton.m_nFlag[0]".into());
        }
        let flags = m.info().map_err(err)?.flags;
        e.set_model_flags(flags ^ 0x1).map_err(err)?;
        want.entry(data).or_default().push("m_modelInfo.m_nFlags".into());
        let out = e.to_bytes().map_err(err)?;
        let (ra, rb) = (Resource::parse(item.bytes).unwrap(), Resource::parse(&out).unwrap());
        let rerl = ra.find(FourCC::RERL).map(|x| x.0);
        for i in 0..ra.blocks().len() {
            let w = want.get(&i).cloned().map(|mut v| {
                v.sort();
                v.dedup();
                v
            });
            match w {
                Some(w) => {
                    let got = sorted(changed_leaves(&block_doc(item.bytes, i), &block_doc(&out, i)));
                    if got != w {
                        return Err(format!("block {i}: changed {got:?}, wanted {w:?}"));
                    }
                    g.count("edited blocks checked leaf by leaf", 1);
                }
                None if Some(i) == rerl && first.is_some() => {
                    let refs: Vec<String> = s2_resource::rerl::read(rb.block(i).unwrap()).unwrap().into_iter().map(|r| r.name).collect();
                    if !refs.iter().any(|r| r == new_mat) {
                        return Err("the reference list lacks the new material".into());
                    }
                }
                None if ra.block(i) != rb.block(i) => return Err(format!("block {i} ({}) changed", ra.blocks()[i].kind)),
                None => {}
            }
        }
        // The inverse edits give the original bytes back.
        let mut back = Model::parse(&out).map_err(err)?;
        if let Some(i) = cam {
            let a = &atts[i];
            back.set_attachment(&a.key, &AttachmentEdit { offset: Some(a.influences[0].offset), ..Default::default() }).map_err(err)?;
        }
        if let Some(mat) = &first {
            back.replace_material(new_mat, mat).map_err(err)?;
        }
        if let Some(b) = bones.first() {
            back.set_bone_flags(&b.name, b.flags).map_err(err)?;
        }
        back.set_model_flags(flags).map_err(err)?;
        let again = back.to_bytes().map_err(err)?;
        let (r0, r1) = (Resource::parse(item.bytes).unwrap(), Resource::parse(&again).unwrap());
        for i in 0..r0.blocks().len() {
            if Some(i) == rerl {
                // The list is rewritten sorted; compare it as a list.
                let mut a = s2_resource::rerl::read(r0.block(i).unwrap()).unwrap();
                let mut b = s2_resource::rerl::read(r1.block(i).unwrap()).unwrap();
                a.sort_by(|x, y| x.name.cmp(&y.name));
                b.sort_by(|x, y| x.name.cmp(&y.name));
                if a != b {
                    return Err("the reference list did not come back".into());
                }
                continue;
            }
            if r0.block(i) != r1.block(i) {
                return Err(format!("block {i} did not come back"));
            }
        }
        if again != item.bytes {
            return Err("the inverse edits did not give the file back".into());
        }
        g.count("inverse gives the same file", 1);
        if !Model::parse(&out).map_err(err)?.attachments_agree().map_err(err)? {
            return Err("the meshes disagree after the edits".into());
        }
        // A new attachment: only the new entry's leaves appear, in every mesh.
        if let Some(b) = bones.first() {
            let mut add = m.clone();
            add.set_attachment("s2_model_test", &AttachmentEdit { bone: Some(b.name.clone()), offset: Some([1.0, 2.0, 3.0]), ..Default::default() })
                .map_err(err)?;
            let out = add.to_bytes().map_err(err)?;
            let n = atts.len();
            for &blk in &mdats {
                let got = changed_leaves(&block_doc(item.bytes, blk), &block_doc(&out, blk));
                let prefix = format!("m_attachments[{n}]");
                if got.is_empty() || got.iter().any(|x| !x.to_string().starts_with(&prefix)) {
                    return Err(format!("adding changed {:?}", sorted(got)));
                }
            }
            let m2 = Model::parse(&out).map_err(err)?;
            if !m2.attachments_agree().map_err(err)? || m2.attachments().map_err(err)?.len() != n + 1 {
                return Err("the new attachment is not in every mesh".into());
            }
            g.count("attachment added in every mesh", 1);
            // Removing it again gives the file back.
            let mut back = m2.clone();
            back.remove_attachment("S2_MODEL_TEST").map_err(err)?;
            if back.to_bytes().map_err(err)? != item.bytes {
                return Err("removing the added attachment did not give the file back".into());
            }
        }
        Ok(())
    })();
    match r {
        Ok(()) => g.edits.pass("hero"),
        Err(why) => g.edits.fail("hero", item.path, &why),
    }
}

// Physics taken out and put back through the API gives the file again.
fn physics(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    if m.physics().is_none() {
        return;
    }
    let r: Result<(), String> = (|| {
        let err = |e: s2_model::Error| e.to_string();
        let mut e = m.clone();
        let p = e.remove_physics().map_err(err)?.ok_or("no physics came out")?;
        let without = e.to_bytes().map_err(err)?;
        let w = Model::parse(&without).map_err(err)?;
        if w.physics().is_some() || !w.oddities().is_empty() || w.block_count() + 1 != m.block_count() {
            return Err(format!("without physics: {:?}", w.oddities()));
        }
        e.set_physics(p).map_err(err)?;
        if e.to_bytes().map_err(err)? != item.bytes {
            return Err("put back, the bytes differ".into());
        }
        // From the file without physics, too.
        let mut w2 = Model::parse(&without).map_err(err)?;
        w2.set_physics(m.physics().unwrap().to_vec()).map_err(err)?;
        if w2.to_bytes().map_err(err)? != item.bytes {
            return Err("put back from the written file, the bytes differ".into());
        }
        Ok(())
    })();
    match r {
        Ok(()) => g.phys.pass("vmdl_c"),
        Err(why) => g.phys.fail("vmdl_c", item.path, &why),
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_model_maps_views_and_edits() {
    let Some(corpus) = Corpus::open() else { return };
    let mut g = Gate::default();
    let filter = Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None };
    let start = Instant::now();
    corpus.for_each(&filter, |item| {
        let m = match Model::parse(item.bytes) {
            Ok(m) => m,
            Err(e) => return g.parse.fail("vmdl_c", item.path, &e.to_string()),
        };
        block_map(&mut g, item, &m);
        views(&mut g, item, &m);
        no_op(&mut g, item, &m);
        physics(&mut g, item, &m);
        if item.path.starts_with("models/heroes") {
            real_edits(&mut g, item, &m);
        }
    });
    println!("{} models in {:.1} s", g.parse.passed() + g.parse.failed(), start.elapsed().as_secs_f64());
    for (k, n) in &g.n {
        println!("{n:>8}  {k}");
    }
    for (name, r) in [
        ("block map", &g.parse),
        ("rebuild identical", &g.same),
        ("typed views", &g.views),
        ("no-op edits", &g.noop),
        ("real edits on hero models", &g.edits),
        ("physics out and back", &g.phys),
    ] {
        println!("\n## {name}\n");
        r.print();
    }
    println!("\n{} models without an oddity; meshes the masks always hide: {:#?}", g.parse.passed(), g.hidden);
    g.parse.assert_all_pass();
    assert_eq!(g.parse.passed(), 6689);
    assert_eq!(
        g.hidden,
        [
            "models/heroes_wip/deadpack/deadpack.vmdl_c primary_weapon_phys_hull_only",
            "models/heroes_wip/priest/priest.vmdl_c head_ui_gritty_cigar",
            "models/heroes_wip/priest/priest.vmdl_c head_ui_psycho_cigar",
            "models/npc/trooper/super_trooper_humanoid.vmdl_c shield",
        ]
    );
    g.same.assert_all_pass();
    g.views.assert_all_pass();
    g.noop.assert_all_pass();
    g.edits.assert_all_pass();
    g.phys.assert_all_pass();
}
