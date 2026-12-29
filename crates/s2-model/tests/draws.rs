//! Every draw call of every game model: buffers, index ranges, triangles and what the game draws by default.
//!
//! cargo test -p s2-model --features mesh --release --test draws -- --ignored --nocapture

#![cfg(feature = "mesh")]
#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::collections::{BTreeMap, HashMap};

use s2_model::{BufferAt, BufferInfo, Draw, Model};
use s2_testkit::{Corpus, Filter, Item, Report};

#[derive(Default)]
struct Gate {
    draws: Report,
    triangles: Report,
    ranges: Report,
    shown: Report,
    parts: Report,
    flag: Report,
    masks: Report,
    colors: Report,
    // Default draw calls per archive: all, with `COLOR` 0, with `COLOR` 1 alone, with the tint under its own semantic name.
    coloured: BTreeMap<String, [u64; 4]>,
    n: BTreeMap<String, u64>,
    // Default triangles whose face normal agrees with the vertex normals, and those against them.
    facing: [u64; 2],
}

impl Gate {
    fn count(&mut self, k: impl Into<String>, by: u64) {
        *self.n.entry(k.into()).or_default() += by;
    }
}

// Triangles wound along their vertex normals, and against them; flat and undecided ones count in neither.
fn facing(p: &s2_model::Part) -> [u64; 2] {
    let mut n = [0; 2];
    if p.normals.is_empty() {
        return n;
    }
    for t in &p.triangles {
        let [a, b, c] = t.map(|i| p.positions[i as usize]);
        let sub = |x: [f32; 3], y: [f32; 3]| [x[0] - y[0], x[1] - y[1], x[2] - y[2]];
        let (e, f) = (sub(b, a), sub(c, a));
        let face = [e[1] * f[2] - e[2] * f[1], e[2] * f[0] - e[0] * f[2], e[0] * f[1] - e[1] * f[0]];
        let along: f32 = t.iter().map(|&i| p.normals[i as usize]).map(|n| n[0] * face[0] + n[1] * face[1] + n[2] * face[2]).sum();
        if along != 0.0 {
            n[usize::from(along < 0.0)] += 1;
        }
    }
    n
}

// The colours of a draw call's part against the bytes its layout points at, read here from the unpacked buffer.
fn colours(g: &mut Gate, item: &Item<'_>, m: &Model<'_>, d: &Draw, info: &BufferInfo) {
    let layout = info.layout.as_ref().unwrap();
    let find = |semantic: &str, index: u32| layout.elements.iter().find(|e| e.semantic_index == index && e.semantic.eq_ignore_ascii_case(semantic));
    let (tint, baked, named) = (find("COLOR", 0), find("COLOR", 1), find("VertexPaintTintColor", 0));
    let archive = item.archive.parent().and_then(|p| p.file_name()).unwrap().to_string_lossy().into_owned();
    let n = g.coloured.entry(archive).or_default();
    for (k, yes) in [true, tint.is_some(), tint.is_none() && baked.is_some(), named.is_some()].into_iter().enumerate() {
        n[k] += u64::from(yes);
    }
    let part = m.parts(std::slice::from_ref(d)).unwrap().remove(0);
    let Some(e) = tint else {
        return if part.colors.is_empty() { g.colors.pass("none") } else { g.colors.fail("none", item.path, "colours without COLOR 0") };
    };
    g.count(format!("default draw calls with COLOR 0 as {} {:?}", e.format.name().unwrap(), e.shader_semantic), 1);
    let raw = m.decode_buffer(info.at).unwrap();
    let mut seen = std::collections::HashSet::new();
    let used: Vec<u32> = m.triangles(d).unwrap().into_iter().flatten().filter(|v| seen.insert(*v)).collect();
    let want = used.iter().map(|&v| {
        let at = v as usize * info.stride as usize + e.offset as usize;
        [0, 1, 2, 3].map(|k| f32::from(raw[at + k]) / 255.0)
    });
    match part.colors.len() == used.len() && want.eq(part.colors.iter().copied()) {
        true => g.colors.pass("COLOR 0"),
        false => g.colors.fail("COLOR 0", item.path, "other values than the stored bytes"),
    }
}

fn model(g: &mut Gate, item: &Item<'_>, m: &Model<'_>) {
    let draws = match m.draws() {
        Ok(d) => d,
        Err(e) => return g.draws.fail("model", item.path, &e.to_string()),
    };
    g.draws.pass("model");
    if m.mesh_count() == 0 {
        g.count("models without meshes", 1);
        return;
    }
    let groups = m.default_mesh_groups().unwrap();
    let lods = m.lods().unwrap();
    g.count(
        format!("LOD masks of meshes: {:?}", {
            let mut v = lods.mesh_masks.clone();
            v.sort_unstable();
            v.dedup();
            v.len().min(6)
        }),
        1,
    );
    for mask in &lods.mesh_masks {
        g.count(format!("mesh LOD mask {mask:#x}"), 1);
    }
    // The masks read here, against what the crate says is drawn at each LOD.
    let bodies = m.body_groups().unwrap().mesh_masks;
    let wrong = draws.iter().find(|d| (0..8).any(|lod| d.drawn(lod, groups) != (lods.mesh_masks[d.mesh] & (1 << lod) != 0 && bodies[d.mesh] & groups != 0)));
    match wrong {
        None => g.masks.pass("model"),
        Some(d) => g.masks.fail("model", item.path, &format!("mesh {} drawn against its masks", d.mesh)),
    }
    let shown = draws.iter().filter(|d| d.drawn(0, groups)).count();
    g.count(format!("default draws: all {}", shown == draws.len()), 1);
    if groups != u64::MAX && !m.body_groups().unwrap().names.is_empty() {
        g.count("models with body groups", 1);
    }
    match shown {
        0 => {
            let bg = m.body_groups().unwrap();
            // Body groups whose default choice holds no mesh (an "off" choice) leave such a model empty.
            let why = format!("nothing drawn: default {groups:#x}, mesh groups {:?}, LOD masks {:?}, names {:?}", bg.mesh_masks, lods.mesh_masks, bg.names);
            g.shown.fail("model", item.path, &why);
        }
        _ => g.shown.pass("model"),
    }
    match m.parts(&draws) {
        Ok(all) => {
            let mut materials: Vec<&str> = all.iter().map(|p| p.material.as_str()).collect();
            materials.sort_unstable();
            if materials.windows(2).any(|w| w[0] == w[1]) {
                g.count("models with a material both skinned and unskinned", 1);
            }
            let unweighted = all.iter().any(|p| p.influences > 0 && p.weights.chunks_exact(p.influences).any(|w| w.iter().sum::<f32>() < 0.5));
            match unweighted {
                false => g.parts.pass("all draws weighted"),
                true => g.parts.fail("all draws weighted", item.path, "a skinned part has a vertex without weight"),
            }
        }
        Err(e) => g.parts.fail("all draws", item.path, &e.to_string()),
    }
    match m.default_parts() {
        Ok(parts) => {
            g.parts.pass("model");
            let infos: HashMap<BufferAt, BufferInfo> = m.buffers().unwrap().into_iter().map(|b| (b.at, b)).collect();
            let shown = m.default_draws().unwrap();
            for d in &shown {
                colours(g, item, m, d, &infos[&d.vertex_buffers[0]]);
            }
            for p in &parts {
                g.count("default parts", 1);
                let mut with = [0; 2];
                for d in shown.iter().filter(|d| d.material == p.material) {
                    let layout = infos[&d.vertex_buffers[0]].layout.as_ref().unwrap();
                    with[usize::from(layout.elements.iter().any(|e| e.semantic_index == 0 && e.semantic.eq_ignore_ascii_case("COLOR")))] += 1;
                }
                g.count(format!("default parts with colours {}", !p.colors.is_empty()), 1);
                match with {
                    [0, _] | [_, 0] => {}
                    [no, yes] => {
                        println!("mixed part: {} {}: {yes} draw calls with COLOR 0, {no} without", item.path, p.material);
                        g.count("default parts mixing draw calls with and without colours", 1);
                    }
                }
                if p.colors.is_empty() != (with[1] == 0) {
                    g.parts.fail("colours", item.path, "a part has colours exactly when one of its draw calls has them");
                }
                let [along, against] = facing(p);
                g.facing[0] += along;
                g.facing[1] += against;
                g.count("default part vertices", p.positions.len() as u64);
                g.count("default part triangles", p.triangles.len() as u64);
                g.count(
                    format!(
                        "default parts with normals {} tangents {} uv0 {} influences {}",
                        !p.normals.is_empty(),
                        !p.tangents.is_empty(),
                        !p.uv0.is_empty(),
                        p.influences
                    ),
                    1,
                );
                let k = p.influences;
                if k > 1 && p.weights.chunks_exact(k).any(|w| (w.iter().sum::<f32>() - 1.0).abs() > 0.5 / 255.0) {
                    g.parts.fail("weights", item.path, "a vertex's weights do not sum to 1");
                }
            }
        }
        Err(e) => g.parts.fail("model", item.path, &e.to_string()),
    }
    for d in &draws {
        let old = matches!(d.index_buffer, BufferAt::Vbib { .. });
        let label = if old { "old" } else { "new" };
        g.count(format!("draw calls binding {} vertex buffers", d.vertex_buffers.len()), 1);
        g.count(format!("index size {}", d.index_size), 1);
        let bad = if d.index_count == 0 {
            Some("no indices")
        } else if !d.index_count.is_multiple_of(3) {
            Some("not whole triangles")
        } else {
            None
        };
        match bad {
            None => g.ranges.pass(label),
            Some(why) => g.ranges.fail(label, item.path, why),
        }
        match m.triangles(d) {
            Ok(t) => {
                g.triangles.pass(label);
                g.count("triangles", t.len() as u64);
                g.count("triangles with a repeated index", t.iter().filter(|t| t[0] == t[1] || t[1] == t[2] || t[0] == t[2]).count() as u64);
                if d.drawn(0, groups) {
                    g.count("triangles drawn at LOD 0 by default", t.len() as u64);
                }
            }
            Err(e) => g.triangles.fail(label, item.path, &e.to_string()),
        }
        let packed = d.vertex_buffers.iter().any(|&at| {
            m.buffers()
                .unwrap()
                .into_iter()
                .find(|b| b.at == at)
                .and_then(|b| b.layout)
                .is_some_and(|l| l.elements.iter().any(|e| e.semantic.eq_ignore_ascii_case("NORMAL") && e.format.0 == 42))
        });
        g.count(format!("compressed flag {} with a packed normal {packed}", d.compressed_normal_tangent), 1);
        match (packed, d.compressed_normal_tangent) {
            (true, false) => g.flag.fail(label, item.path, "packed normal without the flag"),
            _ => g.flag.pass(label),
        }
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_draw_call_resolves_and_draws_triangles() {
    let Some(corpus) = Corpus::open() else { return };
    let mut g = Gate::default();
    let filter = Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None };
    let mut files = 0;
    corpus.for_each(&filter, |item| {
        files += 1;
        model(&mut g, item, &Model::parse(item.bytes).unwrap());
    });
    println!("{files} models");
    for (archive, [all, tint, baked, named]) in &g.coloured {
        println!("{archive}: {all} default draw calls, {tint} with COLOR 0, {baked} with COLOR 1 only, {named} with VertexPaintTintColor");
    }
    for (k, n) in &g.n {
        println!("{n:>10}  {k}");
    }
    for (name, r) in [
        ("draw calls resolve", &g.draws),
        ("index ranges hold whole triangles", &g.ranges),
        ("triangles decode within their vertex buffers", &g.triangles),
        ("something drawn at LOD 0 with the default body groups (counted, not asserted)", &g.shown),
        ("packed normals drawn with the compressed flag", &g.flag),
        ("default parts assemble, weights summing to 1", &g.parts),
        ("vertex colours are the stored bytes", &g.colors),
        ("drawn at LOD 0 to 7 as the model's masks say", &g.masks),
    ] {
        println!("\n## {name}\n");
        r.print();
    }
    for r in [&g.draws, &g.ranges, &g.triangles, &g.flag, &g.parts, &g.masks, &g.colors] {
        r.assert_all_pass();
    }
    let [along, against] = g.facing;
    // Game build 27678042. Its 27 tints under their own semantic name are all drawn with materials the game does not ship.
    let coloured: Vec<_> = g.coloured.iter().map(|(a, n)| (a.as_str(), *n)).collect();
    assert_eq!(coloured, [("citadel", [10_155, 4_358, 36, 27]), ("core", [76, 0, 0, 0])]);
    let n = |k: &str| g.n.get(k).copied().unwrap_or(0);
    assert_eq!(["default parts", "default part vertices", "default part triangles"].map(n), [10_024, 30_374_977, 34_643_201]);
    assert_eq!(n("models with a material both skinned and unskinned"), 8);
    assert_eq!(["default parts with colours true", "default parts mixing draw calls with and without colours"].map(n), [4_317, 0]);
    let share = along as f64 / (along + against).max(1) as f64;
    println!("default triangles wound along their normals: {along} of {}, {:.2} %", along + against, share * 100.0);
    assert!(share >= 0.98, "triangles wound against their normals: {:.2} %", (1.0 - share) * 100.0);
}

/// Game models with bytes flipped in every block: every mesh call returns values or an error, quickly.
#[test]
#[ignore = "reads the installed game"]
fn flipped_game_models_never_panic() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None };
    let picks = ["models/heroes_staging/haze/haze.vmdl_c", "models/heroes_wip/abrams/abrams.vmdl_c", "models/props_industrial/barrel_01.vmdl_c"];
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let (mut runs, mut errors, mut slowest) = (0, 0, std::time::Duration::ZERO);
    let begin = std::time::Instant::now();
    corpus.for_each(&filter, |item| {
        if !picks.contains(&item.path) {
            return;
        }
        let res = s2_resource::Resource::parse(item.bytes).unwrap();
        let blocks: Vec<(usize, usize)> =
            (0..res.blocks().len()).filter_map(|i| res.block(i).map(|b| (b.as_ptr() as usize - item.bytes.as_ptr() as usize, b.len()))).collect();
        for &(start, len) in &blocks {
            for _ in 0..12 {
                let mut f = item.bytes.to_vec();
                for _ in 0..=next() % 4 {
                    let at = start + (next() as usize) % len.max(1);
                    f[at] ^= 1 << (next() % 8);
                }
                let t = std::time::Instant::now();
                runs += 1;
                let parsed = Model::parse(&f);
                if t.elapsed() > std::time::Duration::from_secs(2) {
                    eprintln!("SLOW PARSE {:?} {} block at {start}", t.elapsed(), item.path);
                }
                let Ok(m) = parsed else {
                    errors += 1;
                    continue;
                };
                for b in m.buffers().unwrap_or_default() {
                    errors += usize::from(m.attributes(b.at).is_err());
                }
                if let Ok(d) = m.draws() {
                    for d in &d {
                        errors += usize::from(m.triangles(d).is_err());
                    }
                }
                errors += usize::from(m.default_parts().is_err());
                let took = t.elapsed();
                if took > std::time::Duration::from_secs(2) {
                    eprintln!("SLOW {:?} {} block at {start}", took, item.path);
                }
                slowest = slowest.max(took);
            }
        }
    });
    println!("{runs} flipped files, {errors} errors returned, slowest {slowest:?}, all in {:?}", begin.elapsed());
    assert!(runs > 0 && slowest < std::time::Duration::from_secs(10));
}
