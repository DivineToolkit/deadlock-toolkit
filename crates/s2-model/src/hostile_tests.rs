//! Damaged models return errors: no panic, no hang.

use std::time::{Duration, Instant};

use s2_kv3::Version;

use crate::testutil::{old_form, two_meshes};
use crate::{AttachmentEdit, Model};

const LIMIT: Duration = Duration::from_secs(30);

// Everything a caller can do with a model that parsed.
fn exercise(bytes: &[u8]) {
    let Ok(m) = Model::parse(bytes) else { return };
    let _ = (
        m.name(),
        m.info(),
        m.skeleton(),
        m.material_groups(),
        m.body_groups(),
        m.lods(),
        m.ref_meshes(),
        m.anim_graphs(),
        m.nm_skeletons(),
        m.remapping(),
        m.refs(),
    );
    let _ = (m.attachments(), m.attachments_agree(), m.oddities(), m.roles(), m.camera_attachments(), m.physics());
    #[cfg(feature = "mesh")]
    if let Ok(bufs) = m.buffers() {
        for b in bufs {
            if let Ok(d) = m.decode_buffer(b.at) {
                let mut e = m.clone();
                let _ = e.set_buffer(b.at, &d).map(|()| e.to_bytes());
            }
        }
    }
    for mesh in m.meshes() {
        let _ = (mesh.scene_objects(), mesh.skeleton(), mesh.attachments(), mesh.morph_set());
    }
    assert!(m.to_bytes().is_ok());
    let mut e = m.clone();
    let _ = e.set_attachment("near_00", &AttachmentEdit { offset: Some([1.0; 3]), ..Default::default() });
    let _ = e.set_attachment("new", &AttachmentEdit { bone: Some("root".into()), ..Default::default() });
    let _ = e.replace_material(crate::testutil::MAT, "x.vmat");
    let _ = e.set_bone_flags("head", 1);
    let _ = e.remove_attachment("standing_pivot");
    if let Ok(Some(p)) = e.remove_physics() {
        let _ = e.set_physics(p);
    }
    if let Ok(out) = e.to_bytes() {
        let _ = Model::parse(&out).map(|m| m.attachments());
    }
    if let Ok(m) = Model::parse_with(bytes, crate::Limits::default().with_lenient(true)) {
        let _ = m.to_bytes();
    }
}

#[test]
fn truncated_and_flipped_files_never_panic() {
    let start = Instant::now();
    for f in [two_meshes(Version::V5), old_form(Version::V4)] {
        for n in (0..f.len()).step_by(7) {
            exercise(&f[..n]);
        }
        for at in (0..f.len()).step_by(5) {
            for v in [0x00, 0x7F, 0xFF] {
                let mut g = f.clone();
                g[at] = v;
                exercise(&g);
            }
        }
    }
    assert!(start.elapsed() < LIMIT, "took {:?}", start.elapsed());
}
