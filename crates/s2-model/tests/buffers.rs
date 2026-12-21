//! Every buffer of every model of the installed game: decode against the reference codec, re-encode to Valve's
//! bytes, rewrite, draw calls and positions inside their bounds.
//!
//! cargo test -p s2-model --features mesh --release --test buffers -- --ignored --nocapture

#![cfg(feature = "mesh")]
#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use s2_model::vbib::Vbib;
use s2_model::{decode_stored, encode_stored, meshopt, BufferAt, BufferInfo, BufferList, Model, MAX_BUFFER_BYTES};
use s2_resource::FourCC;
use s2_testkit::{Corpus, Filter, Item, Report};

/// The reference codec, independent of the crate's own.
mod reference {
    use meshopt::ffi;

    pub fn decode_vertices(s: &[u8], count: usize, stride: usize) -> Option<Vec<u8>> {
        let mut out = vec![0u8; count * stride];
        // SAFETY: `out` holds `count * stride` bytes and `s` is a valid slice.
        let r = unsafe { ffi::meshopt_decodeVertexBuffer(out.as_mut_ptr().cast(), count, stride, s.as_ptr(), s.len()) };
        (r == 0).then_some(out)
    }

    pub fn decode_indices(s: &[u8], count: usize, size: usize) -> Option<Vec<u8>> {
        let mut out = vec![0u8; count * size];
        // SAFETY: `out` holds `count * size` bytes and `s` is a valid slice.
        let r = unsafe { ffi::meshopt_decodeIndexBuffer(out.as_mut_ptr().cast(), count, size, s.as_ptr(), s.len()) };
        (r == 0).then_some(out)
    }
}

#[derive(Default)]
struct Gate {
    decode: Report,
    reference: Report,
    valve: Report,
    again: Report,
    rewrite: Report,
    vbib: Report,
    edit: Report,
    layouts: Report,
    draws: Report,
    bounds: Report,
    n: BTreeMap<String, usize>,
    distinct: BTreeMap<&'static str, BTreeSet<String>>,
    largest: u64,
}

impl Gate {
    fn count(&mut self, key: impl Into<String>) {
        *self.n.entry(key.into()).or_default() += 1;
    }
}

fn kind(b: &BufferInfo) -> &'static str {
    match b.at {
        BufferAt::List { list, .. } => match list {
            BufferList::Vertex => "vertex",
            BufferList::Index => "index",
            BufferList::Tools => "tools",
        },
        BufferAt::Vbib { index: false, .. } => "old vertex",
        BufferAt::Vbib { index: true, .. } => "old index",
        BufferAt::ToolsVbib { .. } => "old tools",
    }
}

// The coded stream: the stored bytes, unpacked when ZSTD.
fn stream_of(m: &Model<'_>, b: &BufferInfo) -> Vec<u8> {
    let stored = match b.at {
        BufferAt::List { .. } => m.block(b.block).unwrap().to_vec(),
        BufferAt::Vbib { index, buffer, .. } => {
            let v = Vbib::parse(m.block(b.block).unwrap()).unwrap();
            (if index { v.index } else { v.vertex }).swap_remove(buffer).data
        }
        BufferAt::ToolsVbib { buffer, .. } => Vbib::parse(m.block(b.block).unwrap()).unwrap().vertex.swap_remove(buffer).data,
    };
    if !b.codec.zstd {
        return stored;
    }
    let mut out = Vec::with_capacity(b.count as usize * b.stride as usize);
    zstd_safe::decompress(&mut out, &stored).unwrap();
    out
}

// The reference decoder against the crate's, and the crate's encoder against Valve's bytes and the reference.
fn codec(g: &mut Gate, item: &Item<'_>, m: &Model<'_>, b: &BufferInfo, decoded: &[u8]) {
    let k = kind(b);
    let stream = stream_of(m, b);
    let (count, stride) = (b.count as usize, b.stride as usize);
    let z = if b.codec.zstd { " zstd" } else { "" };
    if b.codec.vertex {
        let ver = meshopt::vertex_version(&stream);
        let label = format!("{k}{z} vertex v{}", ver.unwrap_or(9));
        if reference::decode_vertices(&stream, count, stride).as_deref() == Some(decoded) {
            g.reference.pass(&label);
        } else {
            g.reference.fail(&label, item.path, "the reference decodes other bytes");
        }
        // At the stream's own version, at the compiler's level.
        let ours = meshopt::encode_vertices_with(decoded, stride, ver.unwrap_or(1), meshopt::COMPILER_LEVEL).unwrap();
        if ours == stream {
            g.valve.pass(&label);
        } else {
            g.valve.fail(&label, item.path, &format!("{} bytes, Valve's {}", ours.len(), stream.len()));
        }
        let compiler = meshopt::encode_vertices(decoded, stride).unwrap();
        if reference::decode_vertices(&compiler, count, stride).as_deref() == Some(decoded) {
            g.reference.pass("crate v1 level 3 encode, reference decode");
        } else {
            g.reference.fail("crate v1 level 3 encode, reference decode", item.path, "differs");
        }
    } else {
        let label = format!("{k}{z} index v{}", meshopt::index_version(&stream).unwrap_or(9));
        if reference::decode_indices(&stream, count, stride).as_deref() == Some(decoded) {
            g.reference.pass(&label);
        } else {
            g.reference.fail(&label, item.path, "the reference decodes other bytes");
        }
        let ours = meshopt::encode_indices(decoded, stride).unwrap();
        if ours == stream {
            g.valve.pass(&label);
        } else {
            g.valve.fail(&label, item.path, "differs");
        }
        if reference::decode_indices(&ours, count, stride).as_deref() == Some(decoded) {
            g.reference.pass("crate index encode, reference decode");
        } else {
            g.reference.fail("crate index encode, reference decode", item.path, "differs");
        }
    }
}

// Float3 positions inside the union of the mesh's scene-object bounds.
fn bounds(g: &mut Gate, item: &Item<'_>, m: &Model<'_>, b: &BufferInfo, decoded: &[u8]) {
    let Some(l) = &b.layout else { return };
    let Some(p) = l.elements.iter().find(|e| e.semantic.eq_ignore_ascii_case("POSITION") && e.semantic_index == 0) else { return };
    let mesh = match b.at {
        BufferAt::List { mesh, list: BufferList::Vertex, .. } | BufferAt::Vbib { mesh, index: false, .. } => mesh,
        _ => return,
    };
    let label = format!("POSITION {}", p.format.name().unwrap_or("?"));
    if p.format.0 != 6 {
        g.count(format!("positions not checked: {label}"));
        return;
    }
    let objects = m.mesh(mesh).unwrap().scene_objects().unwrap();
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for o in &objects {
        for i in 0..3 {
            lo[i] = lo[i].min(o.min[i]);
            hi[i] = hi[i].max(o.max[i]);
        }
    }
    let slack = (0..3).map(|i| hi[i] - lo[i]).fold(0f32, f32::max) * 1e-3 + 1e-3;
    let off = p.offset as usize;
    for v in decoded.chunks_exact(b.stride as usize) {
        let x: Vec<f32> = (0..3).map(|i| f32::from_le_bytes(v[off + 4 * i..off + 4 * i + 4].try_into().unwrap())).collect();
        if (0..3).any(|i| !(x[i] >= lo[i] - slack && x[i] <= hi[i] + slack)) {
            return g.bounds.fail(&label, item.path, &format!("{x:?} outside {lo:?}..{hi:?}"));
        }
    }
    g.bounds.pass(&label);
}

fn model(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    let buffers = match m.buffers() {
        Ok(b) => b,
        Err(e) => return g.decode.fail("vmdl_c", item.path, &e.to_string()),
    };
    let mut edited = m.clone();
    let mut first_changed: Option<(BufferAt, Vec<u8>)> = None;
    for b in &buffers {
        let k = kind(b);
        let total = u64::from(b.count) * u64::from(b.stride);
        g.largest = g.largest.max(total);
        let coded = (b.stored as u64) < total;
        let decoded = match m.decode_buffer(b.at) {
            Ok(d) if d.len() as u64 == total => d,
            Ok(d) => return g.decode.fail(k, item.path, &format!("{} bytes, want {total}", d.len())),
            Err(e) => return g.decode.fail(k, item.path, &e.to_string()),
        };
        g.decode.pass(k);
        g.count(format!("{k} buffers coded {coded} meshopt {} zstd {}", b.codec.meshopt, b.codec.zstd));
        if coded && b.codec.meshopt && !b.codec.other {
            codec(g, item, m, b, &decoded);
        }
        bounds(g, item, m, b, &decoded);
        // Decode, encode, decode.
        let r = encode_stored(&decoded, b.stride, b.codec).map_err(|e| e.to_string()).and_then(|enc| {
            let back = decode_stored(&enc, b.count, b.stride, b.codec, MAX_BUFFER_BYTES).map_err(|e| e.to_string())?;
            Ok((enc.len() < decoded.len(), back == decoded))
        });
        match r {
            Ok((_, true)) if decoded.is_empty() => g.again.pass(k),
            Ok((smaller, true)) => {
                g.again.pass(k);
                g.count(format!("{k} re-encoded smaller than raw {smaller}"));
            }
            Ok((_, false)) => return g.again.fail(k, item.path, "decoded again differs"),
            Err(e) => return g.again.fail(k, item.path, &e),
        }
        if let Err(e) = edited.set_buffer(b.at, &decoded) {
            return g.rewrite.fail(k, item.path, &e.to_string());
        }
        if first_changed.is_none() && !decoded.is_empty() && b.codec.vertex {
            let mut d = decoded.clone();
            d[0] ^= 0x5A;
            first_changed = Some((b.at, d));
        }
    }
    // Unchanged buffers written back keep the file.
    match edited.to_bytes() {
        Ok(out) if out == item.bytes => g.rewrite.pass("vmdl_c"),
        Ok(_) => g.rewrite.fail("vmdl_c", item.path, "bytes differ"),
        Err(e) => g.rewrite.fail("vmdl_c", item.path, &e.to_string()),
    }
    // A changed buffer is decoded back exactly; every other buffer is untouched.
    if let Some((at, d)) = first_changed {
        let r: Result<(), String> = (|| {
            let mut e = m.clone();
            e.set_buffer(at, &d).map_err(|x| x.to_string())?;
            let out = e.to_bytes().map_err(|x| x.to_string())?;
            let m2 = Model::parse(&out).map_err(|x| x.to_string())?;
            if m2.decode_buffer(at).map_err(|x| x.to_string())? != d {
                return Err("changed buffer decodes differently".into());
            }
            for b in buffers.iter().filter(|b| b.at != at) {
                if m2.decode_buffer(b.at).map_err(|x| x.to_string())? != m.decode_buffer(b.at).map_err(|x| x.to_string())? {
                    return Err(format!("{:?} changed", b.at));
                }
            }
            Ok(())
        })();
        match r {
            Ok(()) => g.edit.pass("vmdl_c"),
            Err(why) => g.edit.fail("vmdl_c", item.path, &why),
        }
    }
    // Draw calls: ranges inside their buffers, and how they cover each buffer (what a count change may update).
    for mesh in 0..m.mesh_count() {
        match m.check_draw_calls(mesh) {
            Ok(()) => g.draws.pass("mesh"),
            Err(e) => g.draws.fail("mesh", item.path, &e.to_string()),
        }
        let draws: Vec<_> = m.mesh(mesh).unwrap().scene_objects().unwrap().into_iter().flat_map(|o| o.draw_calls).collect();
        for b in buffers.iter().filter(|b| s2_model_mesh(b.at) == mesh) {
            let (index, h) = match b.at {
                BufferAt::List { list: BufferList::Vertex, buffer, .. } | BufferAt::Vbib { index: false, buffer, .. } => (false, buffer as u64),
                BufferAt::List { list: BufferList::Index, buffer, .. } | BufferAt::Vbib { index: true, buffer, .. } => (true, buffer as u64),
                _ => continue,
            };
            let binding: Vec<_> = draws.iter().filter(|d| if index { d.index_buffer == h } else { d.vertex_buffers.contains(&h) }).collect();
            let whole = binding.iter().all(|d| {
                if index {
                    d.start_index == 0 && d.index_count == i64::from(b.count)
                } else {
                    d.base_vertex == 0 && d.vertex_count == i64::from(b.count)
                }
            });
            let what = if index { "index" } else { "vertex" };
            g.count(format!("{what} buffers bound by {} draw calls, all drawing the whole buffer {whole}", bucket(binding.len())));
        }
    }
    // Old layout blocks.
    for i in 0..m.block_count() {
        let kind = m.block_kind(i).unwrap();
        if kind != FourCC::MBUF && kind != FourCC::TBUF {
            continue;
        }
        let bytes = m.block(i).unwrap();
        match Vbib::parse(bytes) {
            Ok(v) => {
                g.vbib.pass(&kind.to_string());
                let canonical = v.to_bytes();
                g.count(format!("{kind} written in the compiler's layout byte-identical {}", canonical == bytes));
                if Vbib::parse(&canonical).as_ref() != Ok(&v) {
                    g.vbib.fail(&kind.to_string(), item.path, "written layout reads back differently");
                }
            }
            Err(e) => g.vbib.fail(&kind.to_string(), item.path, e),
        }
    }
    // Layouts.
    for b in &buffers {
        let Some(l) = &b.layout else {
            g.count(format!("{} buffers without layout fields", kind(b)));
            continue;
        };
        if !l.fits() {
            return g.layouts.fail(kind(b), item.path, &format!("{l:?}"));
        }
        g.layouts.pass(kind(b));
        let key = l.elements.iter().map(|e| format!("{}{}:{}@{}", e.semantic, e.semantic_index, e.format.name().unwrap_or("?"), e.offset)).collect::<Vec<_>>();
        let group = match b.at {
            BufferAt::List { list: BufferList::Vertex, .. } => "render",
            BufferAt::List { .. } => "tools",
            _ => "old",
        };
        g.distinct.entry(group).or_default().insert(format!("{} {}", l.stride, key.join(",")));
    }
}

fn s2_model_mesh(at: BufferAt) -> usize {
    match at {
        BufferAt::List { mesh, .. } | BufferAt::Vbib { mesh, .. } | BufferAt::ToolsVbib { mesh, .. } => mesh,
    }
}

fn bucket(n: usize) -> &'static str {
    match n {
        0 => "0",
        1 => "1",
        2..=4 => "2-4",
        _ => "5+",
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_buffer_decodes_and_rewrites() {
    let Some(corpus) = Corpus::open() else { return };
    let mut g = Gate::default();
    let filter = Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None };
    let start = Instant::now();
    let mut files = 0;
    corpus.for_each(&filter, |item| {
        files += 1;
        let m = Model::parse(item.bytes).unwrap();
        model(&mut g, item, &m);
    });
    println!("{files} files, {:.1} s, largest decoded buffer {} bytes", start.elapsed().as_secs_f64(), g.largest);
    for (k, n) in &g.n {
        println!("{n:>8}  {k}");
    }
    for (k, s) in &g.distinct {
        println!("{:>8}  distinct {k} layouts", s.len());
    }
    for (name, r) in [
        ("decode at count * size", &g.decode),
        ("crate decode equals the reference decode", &g.reference),
        ("crate encode equals Valve's stream", &g.valve),
        ("decode, encode, decode", &g.again),
        ("unchanged rewrite", &g.rewrite),
        ("changed buffer", &g.edit),
        ("draw calls inside their buffers", &g.draws),
        ("float3 positions inside the mesh bounds", &g.bounds),
        ("old layout blocks", &g.vbib),
        ("layouts fit their stride", &g.layouts),
    ] {
        println!("\n## {name}\n");
        r.print();
    }
    for r in [&g.decode, &g.reference, &g.valve, &g.again, &g.rewrite, &g.edit, &g.draws, &g.bounds, &g.vbib, &g.layouts] {
        r.assert_all_pass();
    }
}
