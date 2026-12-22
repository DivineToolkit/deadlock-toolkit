//! Every draw call of every game model: buffers, index ranges, triangles and what the game draws by default.
//!
//! cargo test -p s2-model --features mesh --release --test draws -- --ignored --nocapture

#![cfg(feature = "mesh")]
#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::collections::BTreeMap;

use s2_model::{BufferAt, Model};
use s2_testkit::{Corpus, Filter, Item, Report};

#[derive(Default)]
struct Gate {
    draws: Report,
    triangles: Report,
    ranges: Report,
    shown: Report,
    parts: Report,
    flag: Report,
    n: BTreeMap<String, u64>,
}

impl Gate {
    fn count(&mut self, k: impl Into<String>, by: u64) {
        *self.n.entry(k.into()).or_default() += by;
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
    match m.default_parts() {
        Ok(parts) => {
            g.parts.pass("model");
            for p in &parts {
                g.count("default parts", 1);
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
    ] {
        println!("\n## {name}\n");
        r.print();
    }
    for r in [&g.draws, &g.ranges, &g.triangles, &g.flag, &g.parts] {
        r.assert_all_pass();
    }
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
