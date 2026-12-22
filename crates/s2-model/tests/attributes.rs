//! Every vertex attribute of every game model, checked against the geometry it shades.
//!
//! cargo test -p s2-model --features mesh --release --test attributes -- --ignored --nocapture

#![cfg(feature = "mesh")]
#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use s2_model::{unpack_tangent_frame, BufferAt, BufferList, Model, Values, VertexData};
use s2_testkit::{Corpus, Filter, Item, Report};

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn len(a: V3) -> f32 {
    dot(a, a).sqrt()
}
fn unit(a: V3) -> Option<V3> {
    let l = len(a);
    (l > 1e-12 && l.is_finite()).then(|| mul(a, 1.0 / l))
}

/// Counts of cosines in bins, from -1 to 1.
#[derive(Default)]
struct Hist([u64; 8]);

const EDGES: [f32; 7] = [-0.9, -0.5, 0.0, 0.5, 0.9, 0.99, 0.999];

impl Hist {
    fn put(&mut self, c: f32) {
        self.0[EDGES.iter().position(|&e| c < e).unwrap_or(7)] += 1;
    }
    fn total(&self) -> u64 {
        self.0.iter().sum()
    }
    // Share at or above `edge`, one of `EDGES`.
    fn from(&self, edge: f32) -> f64 {
        let k = EDGES.iter().position(|&e| e == edge).unwrap();
        self.0[k + 1..].iter().sum::<u64>() as f64 / self.total().max(1) as f64
    }
    fn print(&self, name: &str) {
        let t = self.total().max(1) as f64;
        let labels = ["< -0.9", "-0.9..-0.5", "-0.5..0", "0..0.5", "0.5..0.9", "0.9..0.99", "0.99..0.999", ">= 0.999"];
        println!("\n{name} ({} vertices)", self.total());
        for (l, n) in labels.iter().zip(self.0) {
            println!("  {l:>12}: {n:>11}  {:6.2} %", n as f64 * 100.0 / t);
        }
    }
}

#[derive(Default)]
struct Gate {
    decode: Report,
    unit_normals: Report,
    unit_tangents: Report,
    perpendicular: Report,
    signs: Report,
    uvs: Report,
    flag: Report,
    n: BTreeMap<String, u64>,
    // Decoded normal against the face normal (counter-clockwise from the stored order) around the vertex.
    faces: Hist,
    faces_by: BTreeMap<String, Hist>,
    // Decoded tangent against the direction of growing U, both made perpendicular to the normal.
    tangent_u: Hist,
    // w * (N x T) against the direction of growing V, and w * (T x N) against it.
    sign_nt: Hist,
    sign_tn: Hist,
    // The same faces against normals unpacked with the two octahedral fields swapped: what a wrong unpacking gives.
    control: Hist,
    worst_float: f32,
}

impl Gate {
    fn count(&mut self, k: impl Into<String>, by: u64) {
        *self.n.entry(k.into()).or_default() += by;
    }
}

fn kind(v: &Values) -> &'static str {
    match v {
        Values::Float { .. } => "float",
        Values::Int { .. } => "int",
        Values::TangentFrame { .. } => "tangent frame",
        Values::Joints { .. } => "joints",
        Values::Weights { .. } => "weights",
        Values::Raw { .. } => "raw",
        _ => "other",
    }
}

fn put(r: &mut Report, item: &Item<'_>, label: &str, bad: Option<String>) {
    match bad {
        None => r.pass(label),
        Some(why) => r.fail(label, item.path, &why),
    }
}

fn buffer_checks(g: &mut Gate, item: &Item<'_>, d: &VertexData, form: &str) {
    if let Some(n) = d.normals() {
        let packed = matches!(d.get("NORMAL", 0).map(|a| &a.values), Some(Values::TangentFrame { .. }));
        let label = format!("{form} {}", if packed { "packed" } else { "float" });
        // A float normal is stored unit length to float precision; the frame is normalized on unpacking.
        let bad = n.iter().position(|v| (len(*v) - 1.0).abs() > 1e-3).map(|i| format!("vertex {i}: {:?}", n[i]));
        put(&mut g.unit_normals, item, &label, bad);
        if let Some(t) = d.tangents() {
            // Float tangents the compiler left as (0, 0, 0) or (1, 0, 0) are counted, not checked.
            let placeholder = |v: &[f32; 4]| !packed && v[1] == 0.0 && v[2] == 0.0 && (v[0] == 0.0 || v[0] == 1.0);
            let held = t.iter().filter(|v| placeholder(v)).count();
            g.count(format!("{label} tangents left as (0, 0, 0) or (1, 0, 0)"), held as u64);
            let bad = t.iter().position(|v| !placeholder(v) && (len([v[0], v[1], v[2]]) - 1.0).abs() > 1e-3).map(|i| format!("vertex {i}: {:?}", t[i]));
            put(&mut g.unit_tangents, item, &label, bad);
            // Stored float tangents are what the compiler wrote: those off perpendicular are counted.
            let off = |a: &V3, b: &[f32; 4]| !placeholder(b) && dot(*a, [b[0], b[1], b[2]]).abs() > if packed { 1e-4 } else { 1e-3 };
            if packed {
                let bad = n.iter().zip(&t).position(|(a, b)| off(a, b)).map(|i| format!("vertex {i}: {:?} {:?}", n[i], t[i]));
                put(&mut g.perpendicular, item, &label, bad);
            } else {
                let worst = n.iter().zip(&t).filter(|(_, b)| !placeholder(b)).map(|(a, b)| dot(*a, [b[0], b[1], b[2]]).abs()).fold(0f32, f32::max);
                g.worst_float = g.worst_float.max(worst);
                g.count(format!("{label} tangents off perpendicular by more than 1e-3"), n.iter().zip(&t).filter(|(a, b)| off(a, b)).count() as u64);
            }
            let bad = t.iter().position(|v| v[3] != 1.0 && v[3] != -1.0).map(|i| format!("vertex {i}: w {}", t[i][3]));
            put(&mut g.signs, item, &label, bad);
        }
    }
    for a in &d.attributes {
        if !a.element.semantic.eq_ignore_ascii_case("TEXCOORD") {
            continue;
        }
        let Values::Float { data, .. } = &a.values else { continue };
        let bad = data.iter().position(|x| !x.is_finite()).map(|i| format!("value {i}: {}", data[i]));
        put(&mut g.uvs, item, form, bad);
    }
}

// Per vertex: summed area-weighted face normals, U and V gradients.
fn geometry(g: &mut Gate, d: &VertexData, control: Option<&Vec<V3>>, tris: &[[usize; 3]], label: &str) {
    let (Some(p), Some(n)) = (d.positions(), d.normals()) else { return };
    let mut face = vec![[0f32; 3]; p.len()];
    let uv = d.uv(0);
    let mut du = vec![[0f32; 3]; p.len()];
    let mut dv = vec![[0f32; 3]; p.len()];
    for t in tris {
        let [a, b, c] = *t;
        let (e1, e2) = (sub(p[b], p[a]), sub(p[c], p[a]));
        let f = cross(e1, e2);
        for &i in t {
            face[i] = add(face[i], f);
        }
        if let Some(uv) = &uv {
            let (s1, t1) = (uv[b][0] - uv[a][0], uv[b][1] - uv[a][1]);
            let (s2, t2) = (uv[c][0] - uv[a][0], uv[c][1] - uv[a][1]);
            let r = s1 * t2 - s2 * t1;
            if r.abs() < 1e-12 {
                continue;
            }
            // Gradients of position along U and V, weighted by the triangle's area through the unnormalized cross.
            let w = len(f) / r.abs();
            let gu = mul(sub(mul(e1, t2), mul(e2, t1)), w / r);
            let gv = mul(sub(mul(e2, s1), mul(e1, s2)), w / r);
            for &i in t {
                du[i] = add(du[i], gu);
                dv[i] = add(dv[i], gv);
            }
        }
    }
    let tangents = d.tangents();
    let by = g.faces_by.entry(label.to_owned()).or_default();
    let mut seen = vec![false; p.len()];
    for t in tris {
        for &i in t {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            let Some(f) = unit(face[i]) else { continue };
            let c = dot(n[i], f);
            g.faces.put(c);
            by.put(c);
            if let Some(w) = control {
                g.control.put(dot(w[i], f));
            }
            let Some(tg) = &tangents else { continue };
            let tv = [tg[i][0], tg[i][1], tg[i][2]];
            let perp = |v: V3| unit(sub(v, mul(n[i], dot(v, n[i]))));
            if let Some(u) = perp(du[i]) {
                g.tangent_u.put(dot(tv, u));
            }
            if let Some(v) = perp(dv[i]) {
                g.sign_nt.put(dot(mul(cross(n[i], tv), tg[i][3]), v));
                g.sign_tn.put(dot(mul(cross(tv, n[i]), tg[i][3]), v));
            }
        }
    }
}

fn indices(raw: &[u8], stride: u32) -> Vec<u32> {
    match stride {
        2 => raw.as_chunks::<2>().0.iter().map(|c| u32::from(u16::from_le_bytes(*c))).collect(),
        _ => raw.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect(),
    }
}

fn model(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    let infos = m.buffers().unwrap();
    let mut decoded: HashMap<BufferAt, VertexData> = HashMap::new();
    let mut controls: HashMap<BufferAt, Vec<V3>> = HashMap::new();
    for b in &infos {
        if !matches!(b.at, BufferAt::List { list: BufferList::Vertex, .. } | BufferAt::Vbib { index: false, .. }) {
            continue;
        }
        let form = if matches!(b.at, BufferAt::Vbib { .. }) { "old" } else { "new" };
        let d = match m.attributes(b.at) {
            Ok(d) => d,
            Err(e) => {
                g.decode.fail(form, item.path, &e.to_string());
                continue;
            }
        };
        g.decode.pass(form);
        for a in &d.attributes {
            let e = &a.element;
            g.count(format!("{form} {} {} {} -> {}", e.semantic.to_ascii_uppercase(), e.semantic_index, e.format.name().unwrap_or("?"), kind(&a.values)), 1);
        }
        g.count("vertices", d.count as u64);
        buffer_checks(g, item, &d, form);
        if let Some(e) = d.get("NORMAL", 0).filter(|a| a.element.format.0 == 42).map(|a| a.element.clone()) {
            let raw = m.decode_buffer(b.at).unwrap();
            let o = e.offset as usize;
            let swapped = raw
                .chunks_exact(b.stride as usize)
                .map(|v| {
                    let p = u32::from_le_bytes(v[o..o + 4].try_into().unwrap());
                    unpack_tangent_frame((p & 0xFFF) | ((p >> 22) & 0x3FF) << 12 | ((p >> 12) & 0x3FF) << 22).0
                })
                .collect();
            controls.insert(b.at, swapped);
        }
        decoded.insert(b.at, d);
    }
    for (mi, mesh) in m.meshes().enumerate() {
        let old = mesh.entry().vbib_block >= 0;
        for o in mesh.scene_objects().unwrap() {
            for (k, dc) in o.draw_calls.iter().enumerate() {
                let _ = k;
                let vat = if old {
                    BufferAt::Vbib { mesh: mi, index: false, buffer: dc.vertex_buffers[0] as usize }
                } else {
                    BufferAt::List { mesh: mi, list: BufferList::Vertex, buffer: dc.vertex_buffers[0] as usize }
                };
                let iat = if old {
                    BufferAt::Vbib { mesh: mi, index: true, buffer: dc.index_buffer as usize }
                } else {
                    BufferAt::List { mesh: mi, list: BufferList::Index, buffer: dc.index_buffer as usize }
                };
                let Some(d) = decoded.get(&vat) else { continue };
                // The draw flag the CPU reader tests before unpacking a 32-bit normal.
                let flag = draw_flag(&mesh, k);
                let normal = d.get("NORMAL", 0).map(|a| a.element.format.0);
                g.count(format!("draw flag {flag} with NORMAL format {normal:?}"), 1);
                if normal == Some(42) && !flag {
                    g.flag.fail("frame", item.path, "a packed normal drawn without m_bUseCompressedNormalTangent");
                } else {
                    g.flag.pass("frame");
                }
                let stride = infos.iter().find(|b| b.at == iat).unwrap().stride;
                let idx = indices(&m.decode_buffer(iat).unwrap(), stride);
                let (s, c, base) = (dc.start_index as usize, dc.index_count as usize, dc.base_vertex as usize);
                let tris: Vec<[usize; 3]> =
                    idx[s..s + c].as_chunks::<3>().0.iter().map(|t| [t[0] as usize + base, t[1] as usize + base, t[2] as usize + base]).collect();
                let label = d.get("NORMAL", 0).map_or("-".to_owned(), |a| a.element.format.name().unwrap_or("?").to_owned());
                geometry(g, d, controls.get(&vat), &tris, &format!("{} NORMAL {label}", if old { "old" } else { "new" }));
            }
        }
    }
}

fn draw_flag(mesh: &s2_model::Mesh<'_>, k: usize) -> bool {
    let p: s2_kv3::Path = format!("m_sceneObjects[0].m_drawCalls[{k}].m_bUseCompressedNormalTangent").parse().unwrap();
    mesh.document().get(&p).and_then(|n| n.as_bool()).unwrap_or(false)
}

#[test]
#[ignore = "reads the installed game"]
fn every_attribute_decodes_and_agrees_with_its_geometry() {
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
    println!("{files} models in {:.1} s", start.elapsed().as_secs_f64());
    for (k, n) in &g.n {
        println!("{n:>10}  {k}");
    }
    println!("largest |N.T| of a stored float tangent: {}", g.worst_float);
    g.faces.print("normal against the face normal around the vertex");
    for (k, h) in &g.faces_by {
        h.print(&format!("  {k}"));
    }
    g.control.print("control: packed normals unpacked with the two fields swapped, against the same faces");
    g.tangent_u.print("tangent against the direction of growing U");
    g.sign_nt.print("w * (N x T) against the direction of growing V");
    g.sign_tn.print("w * (T x N) against the direction of growing V");
    for (name, r) in [
        ("every attribute decodes", &g.decode),
        ("normals unit length", &g.unit_normals),
        ("tangents unit length", &g.unit_tangents),
        ("packed tangent perpendicular to normal", &g.perpendicular),
        ("tangent sign is +1 or -1", &g.signs),
        ("texture coordinates finite", &g.uvs),
        ("packed normals drawn with the compressed flag", &g.flag),
    ] {
        println!("\n## {name}\n");
        r.print();
    }
    for r in [&g.decode, &g.unit_normals, &g.unit_tangents, &g.perpendicular, &g.signs, &g.uvs, &g.flag] {
        r.assert_all_pass();
    }
    // Just under what the game's files give; every wrong unpacking of the normal, angle or sign tried falls below one.
    for (name, share, floor) in [
        ("normals along the face normal", g.faces.from(0.999), 0.59),
        ("tangents along growing U", g.tangent_u.from(0.999), 0.85),
        ("w * (N x T) along growing V", g.sign_nt.from(0.5), 0.93),
    ] {
        println!("{name}: {:.2} %, at least {:.0} %", share * 100.0, floor * 100.0);
        assert!(share >= floor, "{name}: {:.2} %, under {:.0} %", share * 100.0, floor * 100.0);
    }
    let control = g.control.from(0.999);
    assert!(control < 0.1, "the control with swapped fields should miss: {:.2} %", control * 100.0);
}
