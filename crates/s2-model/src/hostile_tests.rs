//! Damaged models return errors: no panic, no hang.

use std::time::{Duration, Instant};

use s2_kv3::Version;

use crate::testutil::{old_form, two_meshes};
use crate::{AttachmentEdit, Model};

// For one damaged file, a few milliseconds of work: a busy machine stays under it, a hang does not.
const LIMIT: Duration = Duration::from_secs(20);

fn exercise(bytes: &[u8]) {
    let start = Instant::now();
    call_everything(bytes);
    assert!(start.elapsed() < LIMIT, "one file took {:?}", start.elapsed());
}

// Everything a caller can do with a model that parsed.
fn call_everything(bytes: &[u8]) {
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
    #[cfg_attr(not(feature = "mesh"), expect(unused_mut, reason = "the shaded model is a mesh fixture"))]
    let mut files = vec![(two_meshes(Version::V5), 7, 5), (old_form(Version::V4), 7, 5)];
    // Sparser over the larger mesh fixture, to keep the run short.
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

/// Bytes this thread holds, their peak and all it ever allocated, for the tests that bound memory and work.
#[cfg(feature = "mesh")]
mod heap {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local!(static HELD: Cell<(isize, isize, usize)> = const { Cell::new((0, 0, 0)) });

    struct Counting;

    fn add(n: isize) {
        let _ = HELD.try_with(|h| {
            let (now, peak, all) = h.get();
            h.set((now + n, peak.max(now + n), all + usize::try_from(n).unwrap_or(0)));
        });
    }

    // SAFETY: every call goes to the system allocator unchanged.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            add(l.size() as isize);
            System.alloc(l)
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            add(-(l.size() as isize));
            System.dealloc(p, l)
        }
    }

    #[global_allocator]
    static COUNTING: Counting = Counting;

    /// What `f` returns, the most bytes it held at once, and all it allocated.
    pub(super) fn measure<T>(f: impl FnOnce() -> T) -> (T, usize, usize) {
        let base = HELD.with(|h| {
            let (now, _, _) = h.get();
            h.set((now, now, 0));
            now
        });
        let out = f();
        let (_, peak, all) = HELD.with(Cell::get);
        (out, usize::try_from(peak - base).unwrap(), all)
    }
}

/// 64 vertex buffers over one block, each decoding to 8 MB through 2,000 overlapping elements.
#[cfg(feature = "mesh")]
#[test]
fn decoded_vertex_buffers_count_together() {
    use crate::testutil::{buffer, field, field_at, one_mesh};
    let mut fields = vec![field("POSITION", 6, 0)];
    fields.extend((0..2000).map(|i| field_at("X", i, 2, 0)));
    let codec = crate::Codec { coded: true, zstd: true, vertex: true, other: false };
    let vertices = crate::encode_stored(&[0; 256 * 16], 16, codec).unwrap();
    let buffers = (0..64).map(|_| buffer(0, 256, 16, (true, true), fields.clone())).collect();
    let draws: Vec<_> = (0..64).map(|b| (b, 0, 3)).collect();
    let f = one_mesh(vertices, vec![0, 0, 1, 0, 2, 0], buffers, buffer(1, 3, 2, (false, false), vec![]), &draws);
    let limit = 9 << 20;
    let m = Model::parse_with(&f, crate::Limits::default().with_max_buffer_bytes(limit)).unwrap();
    let (parts, held, _) = heap::measure(|| m.default_parts().map(|p| p.len()));
    assert!(matches!(parts, Err(crate::Error::TooLarge { .. })), "{parts:?}, {} bytes held for a {} byte file", held, f.len());
    assert!(held < 4 * limit as usize, "{held} bytes held");
}

// `default_parts` of a small file with 2,000 draw calls over one large buffer of `size` bytes: a decode or copy of it
// per draw call would allocate 2,000 times that, whatever the speed of the machine.
#[cfg(feature = "mesh")]
fn assert_decoded_once(f: &[u8], size: usize) {
    assert!(f.len() < 10_000, "{} bytes", f.len());
    let m = Model::parse(f).unwrap();
    let start = Instant::now();
    let (triangles, _, allocated) = heap::measure(|| m.default_parts().unwrap()[0].triangles.len());
    println!("{} byte file, {size} byte buffer: {allocated} bytes allocated in {:?}", f.len(), start.elapsed());
    assert_eq!(triangles, 2000);
    assert!(allocated < 20 * size, "{allocated} bytes allocated");
    assert!(start.elapsed() < Duration::from_secs(60), "took {:?}", start.elapsed());
}

#[cfg(feature = "mesh")]
fn zeros(bytes: usize, stride: u32) -> Vec<u8> {
    crate::encode_stored(&vec![0; bytes], stride, crate::Codec { coded: false, zstd: true, vertex: false, other: false }).unwrap()
}

/// A 48 MB index buffer in a few KB.
#[cfg(feature = "mesh")]
#[test]
fn many_draws_decode_their_index_buffer_once() {
    use crate::testutil::{buffer, field, one_mesh};
    let n = 24 << 20;
    let vertices = vec![buffer(0, 3, 12, (false, false), vec![field("POSITION", 6, 0)])];
    let f = one_mesh(vec![0; 36], zeros(n * 2, 2), vertices, buffer(1, n as u64, 2, (false, true), vec![]), &vec![(0, 0, 3); 2000]);
    assert_decoded_once(&f, n * 2);
}

/// A 12 MB vertex buffer in a few KB: draw calls sharing it take only the vertices they add.
#[cfg(feature = "mesh")]
#[test]
fn many_draws_share_their_vertex_buffer() {
    use crate::testutil::{buffer, field, one_mesh};
    let n = 1 << 20;
    let vertices = vec![buffer(0, n as u64, 12, (false, true), vec![field("POSITION", 6, 0)])];
    let f = one_mesh(zeros(n * 12, 12), vec![0, 0, 1, 0, 2, 0], vertices, buffer(1, 3, 2, (false, false), vec![]), &vec![(0, 0, 3); 2000]);
    assert_decoded_once(&f, n * 12);
}

/// A 6 MB index buffer and a 2 MB vertex buffer with what it decodes to fit a 9 MB limit alone, not together.
#[cfg(feature = "mesh")]
#[test]
fn index_and_vertex_buffers_count_together() {
    use crate::testutil::{buffer, field, one_mesh};
    let (indices, vertices) = (3_000_000u64, 170_000u64);
    let vertex_buffers = vec![buffer(0, vertices, 12, (false, true), vec![field("POSITION", 6, 0)])];
    let index_buffer = buffer(1, indices, 2, (false, true), vec![]);
    let f = one_mesh(zeros(vertices as usize * 12, 12), zeros(indices as usize * 2, 2), vertex_buffers, index_buffer, &[(0, 0, 3)]);
    let limited = |n| Model::parse_with(&f, crate::Limits::default().with_max_buffer_bytes(n)).unwrap().default_parts().map(|p| p.len());
    assert!(matches!(limited(9_000_000), Err(crate::Error::TooLarge { .. })));
    // The vertex buffer counts as stored, as attributes and as positions; then one triangle, two remapped bones and one vertex.
    let need = indices * 2 + vertices * 12 * 3 + 12 + 2 * size_of::<Option<usize>>() as u64 + 96;
    assert!(matches!(limited(need - 1), Err(crate::Error::TooLarge { .. })));
    assert_eq!(limited(need).unwrap(), 1);
}

// `count` vertex buffers over one block of 12 MB of zeros, three vertices of 4 MB each, all drawn.
#[cfg(feature = "mesh")]
fn wide_vertices(count: usize) -> Vec<u8> {
    use crate::testutil::{buffer, field, one_mesh};
    let stride = 4 << 20;
    let buffers = vec![buffer(0, 3, stride, (false, true), vec![field("POSITION", 6, 0)]); count];
    let draws: Vec<_> = (0..count as u64).map(|b| (b, 0, 3)).collect();
    one_mesh(zeros(3 * stride as usize, stride as u32), vec![0, 0, 1, 0, 2, 0], buffers, buffer(1, 3, 2, (false, false), vec![]), &draws)
}

/// Few vertices with a huge stride decode to little but unpack to a lot: the unpacked bytes count too.
#[cfg(feature = "mesh")]
#[test]
fn wide_vertex_buffers_count_as_stored() {
    let f = wide_vertices(1000);
    assert!(f.len() < 20_000, "{} bytes", f.len());
    let limit = 64 << 20;
    let m = Model::parse_with(&f, crate::Limits::default().with_max_buffer_bytes(limit)).unwrap();
    let (parts, held, allocated) = heap::measure(|| m.default_parts().map(|p| p.len()));
    println!("{} byte file: {held} bytes held, {allocated} allocated", f.len());
    assert!(matches!(parts, Err(crate::Error::TooLarge { .. })), "{parts:?}, {allocated} bytes allocated");
    assert!(allocated < 4 * limit as usize, "{allocated} bytes allocated");
}

/// One unpacked copy and one decoded copy of a vertex buffer, whatever is read from it.
#[cfg(feature = "mesh")]
#[test]
fn a_vertex_buffer_is_unpacked_once() {
    let f = wide_vertices(1);
    let m = Model::parse(&f).unwrap();
    let (parts, _, allocated) = heap::measure(|| m.default_parts().unwrap().len());
    assert_eq!(parts, 1);
    assert!(allocated < 3 * (12 << 20), "{allocated} bytes allocated");
}
