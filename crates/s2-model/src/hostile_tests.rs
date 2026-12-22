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
            let _ = (m.attributes(b.at), m.vertices(b.at));
            if let Ok(d) = m.decode_buffer(b.at) {
                let mut e = m.clone();
                let _ = e.set_buffer(b.at, &d).map(|()| e.to_bytes());
            }
        }
    }
    #[cfg(feature = "mesh")]
    {
        if let Ok(draws) = m.draws() {
            for d in &draws {
                let _ = m.triangles(d);
            }
        }
        let _ = (m.default_draws(), m.default_parts());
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
    #[cfg_attr(not(feature = "mesh"), expect(unused_mut, reason = "the shaded model is a mesh fixture"))]
    let mut files = vec![(two_meshes(Version::V5), 7, 5), (old_form(Version::V4), 7, 5)];
    // Sparser over the larger mesh fixture, to stay within the time limit.
    #[cfg(feature = "mesh")]
    files.push((shaded(), 23, 19));
    for (f, cut, flip) in files {
        for n in (0..f.len()).step_by(cut) {
            exercise(&f[..n]);
        }
        for at in (0..f.len()).step_by(flip) {
            for v in [0x00, 0x7F, 0xFF] {
                let mut g = f.clone();
                g[at] = v;
                exercise(&g);
            }
        }
    }
    assert!(start.elapsed() < LIMIT, "took {:?}", start.elapsed());
}

// One mesh with a packed normal, two UV sets, a colour and skinning: the layout most game buffers have.
#[cfg(feature = "mesh")]
fn shaded() -> Vec<u8> {
    use crate::testutil::{field, field_at, skinned};
    let fields = vec![
        field("POSITION", 6, 0),
        field("TEXCOORD", 37, 12),
        field("NORMAL", 42, 16),
        field_at("TEXCOORD", 1, 34, 20),
        field("COLOR", 28, 24),
        field("BLENDINDICES", 30, 28),
        field("BLENDWEIGHT", 28, 32),
    ];
    let v: Vec<u8> = (0u8..36).collect();
    skinned(36, fields, [v.clone(), v].concat())
}

/// Every layout a hostile descriptor can give an element decodes to values or an error, within the limit.
#[cfg(feature = "mesh")]
#[test]
fn hostile_layouts_never_panic_or_overallocate() {
    use crate::model::{BufferAt, BufferList};
    use crate::testutil::{field, field_at, skinned};
    let at = BufferAt::List { mesh: 0, list: BufferList::Vertex, buffer: 0 };
    let limits = crate::Limits::new(None).with_max_buffer_bytes(4096);
    for format in 0..=100u64 {
        for offset in [0i64, 1, 8, 12, 15, 16, 31, -1, i64::from(i32::MAX)] {
            for name in ["NORMAL", "TEXCOORD", "BLENDINDICES", "BLENDWEIGHT", "TANGENT", "X"] {
                let fields = vec![field("POSITION", 6, 0), field_at(name, 0, format, offset), field("BLENDINDICES", 30, 12)];
                let f = skinned(16, fields, vec![0xA5; 32]);
                let Ok(m) = Model::parse_with(&f, limits) else { continue };
                if let Ok(d) = m.attributes(at) {
                    assert_eq!(d.count, 2);
                }
                let _ = (m.vertices(at), m.default_parts());
            }
        }
    }
}
