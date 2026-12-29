//! The normal packing against the game: the shader files' own filters for each slot, and Valve's mips, which the
//! texture compiler made by unpacking, averaging and packing again.
//!
//! cargo test --release -p s2-material --all-features --test packing -- --ignored --nocapture

#[cfg(feature = "shader")]
mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use s2_material::packing::{normal_slots, unpack_normal_alpha_green, unpack_normal_roughness, NormalPacking};
use s2_material::Material;
use s2_testkit::{Corpus, Filter};
use s2_texture::{Pixels, Texture};
use s2_vpk::VpkArchive;

/// The slots of one shader: material count per slot.
type Slots = BTreeMap<String, usize>;

struct Game {
    paks: Vec<VpkArchive>,
    /// Slots `normal_slots` gives, per shader as written.
    slots: BTreeMap<String, Slots>,
    /// Slots with `Normal` in their name that it does not give.
    left: BTreeMap<String, Slots>,
    textures: BTreeMap<String, (NormalPacking, BTreeSet<&'static str>)>,
}

#[expect(clippy::unwrap_used, reason = "a gate stops at the first file it cannot read")]
fn read() -> Option<Game> {
    let corpus = Corpus::open()?;
    let mut game = Game {
        paks: corpus.archives().iter().map(|p| VpkArchive::open(p).unwrap()).collect(),
        slots: BTreeMap::new(),
        left: BTreeMap::new(),
        textures: BTreeMap::new(),
    };
    let filter = Filter { extensions: vec!["vmat_c".into()], every_nth: 1, max_per_extension: None };
    corpus.for_each(&filter, |item| {
        let m = Material::parse(item.bytes).unwrap();
        let shader = m.shader().to_ascii_lowercase();
        let found = normal_slots(&m);
        for s in &found {
            *game.slots.entry(shader.clone()).or_default().entry(s.slot.to_owned()).or_default() += 1;
            let group = match shader.as_str() {
                "pbr.vfx" if item.path.starts_with("models/heroes") => "hero pbr",
                "pbr.vfx" => "other pbr",
                "generic.vfx" => "generic",
                _ => "environment and others",
            };
            let t = game.textures.entry(s.texture.to_owned()).or_insert_with(|| (s.packing, BTreeSet::new()));
            assert_eq!(t.0, s.packing, "{}: two packings", s.texture);
            t.1.insert(group);
        }
        for (slot, _) in m.textures().filter(|(slot, _)| slot.contains("Normal") && !found.iter().any(|f| f.slot == *slot)) {
            *game.left.entry(shader.clone()).or_default().entry(slot.to_owned()).or_default() += 1;
        }
    });
    Some(game)
}

#[cfg(feature = "shader")]
#[test]
#[ignore = "reads the installed game"]
fn the_shader_files_build_these_slots_so() {
    let Some(game) = read() else { return };
    let corpus = Corpus::open().unwrap();
    let install = corpus.install();
    let shaders = [install.citadel_dir(), install.core_dir()].map(|d| VpkArchive::open(d.join("shaders_pc_dir.vpk")).unwrap());
    let refs: Vec<&VpkArchive> = shaders.iter().collect();
    println!("given: {:#?}\nnot given: {:#?}", game.slots, game.left);
    let mut checked = 0;
    for (shader, slots) in &game.slots {
        let info = s2_material::shader::ShaderInfo::load(&refs, shader).unwrap();
        for slot in slots.keys() {
            let texture = info.variable(slot).and_then(|v| v.texture.as_ref()).unwrap();
            let built: Vec<(&str, [u8; 4], usize)> = texture.channels.iter().map(|c| (c.mip.as_str(), c.desc, c.inputs.len())).collect();
            // One processor fills all channels from a normal and a roughness, or red-to-alpha and green from a normal.
            let want =
                if shader == "generic.vfx" { ("MipNormal", [0x30, 0x11, 0xff, 0xff], 1) } else { ("HemiOctIsoRoughness_RG_B", [0x00, 0x11, 0x22, 0x33], 2) };
            assert!(built.contains(&want), "{shader} {slot}: {built:02x?}");
            checked += 1;
        }
    }
    println!("{checked} slots of {} shaders", game.slots.len());
    assert_eq!((checked, game.slots.len()), (16, 10));
    // What is left out, and nothing else.
    let left: Vec<(&str, &str, usize)> = game.left.iter().flat_map(|(s, v)| v.iter().map(|(slot, n)| (s.as_str(), slot.as_str(), *n))).collect();
    let want = [
        ("cables.vfx", "g_tNormal", 17),
        ("citadel_snow.vfx", "g_tModulationNormal", 1),
        ("refract.vfx", "g_tNormal", 12),
        ("simple_water.vfx", "g_tNormal", 1),
    ];
    assert_eq!(left, want);
    assert_eq!(game.slots["pbr.vfx"]["g_tNormalRoughness"], 3275);

    // The filter each texture was built with, by its own record.
    let mut textures = common::Textures::open(&corpus);
    let mut built: BTreeMap<String, usize> = BTreeMap::new();
    for (path, (packing, _)) in &game.textures {
        let mips = textures.get(path).unwrap().mips;
        *built.entry(format!("{packing:?}: {}", mips.join(", "))).or_default() += 1;
    }
    println!("{built:#?}");
    let want = [("AlphaGreen: Box, Normals", 5), ("HemiOctRoughness: HemiOctAnisoRoughness, HemiOctIsoRoughness_RG_B", 3145)];
    assert_eq!(built.iter().map(|(k, n)| (k.as_str(), *n)).collect::<Vec<_>>(), want);
}

const READINGS: [&str; 4] = ["this packing", "bytes averaged (plain x, y)", "plain x, y, renormalised", "octahedron on the axes"];

// The compiler rounds the packed value to a byte; 128 is this decode's zero.
fn byte(v: f64) -> f64 {
    (v * 127.5 + 128.0).round().clamp(0.0, 255.0)
}

// The compiler's mip step for normals: average x and y, rebuild z.
fn mean(four: &[[u8; 3]; 4], unpack: fn([u8; 3]) -> [f64; 3]) -> [f64; 3] {
    let v = four.map(unpack);
    let [x, y] = [0, 1].map(|k| v.iter().map(|n| n[k]).sum::<f64>() / 4.0);
    [x, y, (1.0 - x * x - y * y).max(0.0).sqrt()]
}

fn plain(rgb: [u8; 3]) -> [f64; 3] {
    let [x, y, _] = rgb.map(|v| (f64::from(v) - 128.0) / 127.5);
    let z = (1.0 - x * x - y * y).max(0.0).sqrt();
    let l = (x * x + y * y + z * z).sqrt();
    [x / l, y / l, z / l]
}

fn axes(rgb: [u8; 3]) -> [f64; 3] {
    let [x, y, _] = rgb.map(|v| (f64::from(v) - 128.0) / 127.5);
    let z = (1.0 - x.abs() - y.abs()).max(0.0);
    let l = (x * x + y * y + z * z).sqrt().max(1e-9);
    [x / l, y / l, z / l]
}

fn next_mip(four: &[[u8; 3]; 4]) -> [[f64; 2]; 4] {
    // The encode of the module's docs.
    let [x, y, z] = mean(four, |t| unpack_normal_roughness(t).0.map(f64::from));
    let s = x.abs() + y.abs() + z;
    let bytes = [0, 1].map(|k| (four.iter().map(|t| f64::from(t[k])).sum::<f64>() / 4.0).round());
    let p = mean(four, plain);
    let a = mean(four, axes);
    let t = a[0].abs() + a[1].abs() + a[2];
    [[byte((x + y) / s), byte((x - y) / s)], bytes, [byte(p[0]), byte(p[1])], [byte(a[0] / t), byte(a[1] / t)]]
}

#[derive(Default)]
struct Score {
    texels: usize,
    squares: [f64; 4],
    /// Texels this packing predicts within one level.
    close: usize,
}

impl Score {
    fn rms(&self) -> [f64; 4] {
        self.squares.map(|s| (s / (2 * self.texels.max(1)) as f64).sqrt())
    }

    /// The best other reading's error over this packing's.
    fn margin(&self) -> f64 {
        let e = self.rms();
        e[1].min(e[2]).min(e[3]) / e[0]
    }
}

fn mip(t: &Texture<'_>, m: u8) -> Option<(usize, usize, Vec<[u8; 4]>)> {
    let i = t.decode(m, 0).ok()?;
    let Pixels::Rgba8(p) = i.pixels else { return None };
    Some((i.width as usize, i.height as usize, p.as_chunks::<4>().0.to_vec()))
}

// Only texels where the readings are at least three levels apart decide.
fn score(t: &Texture<'_>) -> Score {
    let mut out = Score::default();
    let top = u8::from(t.header().width.max(t.header().height) > 2048);
    for m in top..(top + 4).min(t.header().mip_count.saturating_sub(1)) {
        let (Some((w, h, a)), Some((w2, h2, b))) = (mip(t, m), mip(t, m + 1)) else { break };
        if (w2 * 2, h2 * 2) != (w, h) || w2 < 8 || h2 < 8 {
            break;
        }
        for (i, got) in b.iter().enumerate() {
            let (x, y) = (i % w2, i / w2);
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| {
                let [r, g, b, _] = a[(2 * y + dy) * w + 2 * x + dx];
                [r, g, b]
            });
            let p = next_mip(&four);
            let apart = |k: usize| (p[k][0] - p[0][0]).abs().max((p[k][1] - p[0][1]).abs());
            if apart(1) < 3.0 || apart(3) < 3.0 {
                continue;
            }
            let d = p.map(|v| [v[0] - f64::from(got[0]), v[1] - f64::from(got[1])]);
            out.texels += 1;
            out.close += usize::from(d[0][0].abs().max(d[0][1].abs()) <= 1.0);
            for (s, d) in out.squares.iter_mut().zip(d) {
                *s += d[0] * d[0] + d[1] * d[1];
            }
        }
    }
    out
}

struct Row {
    texture: String,
    format: &'static str,
    groups: BTreeSet<&'static str>,
    score: Score,
    /// Lowest z and largest distance from length 1 over a small mip.
    z: f32,
    off: f32,
}

#[test]
#[ignore = "reads the installed game"]
fn valve_s_mips_follow_this_packing() {
    let Some(game) = read() else { return };
    let list: Vec<_> = game.textures.iter().collect();
    let next = AtomicUsize::new(0);
    let (rows, missing) = (Mutex::new(Vec::new()), AtomicUsize::new(0));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| {
                while let Some((path, (packing, groups))) = list.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let file = format!("{path}_c");
                    let Some(bytes) = game.paks.iter().find_map(|v| v.get(&file).and_then(|e| v.read(e).ok())) else {
                        missing.fetch_add(1, Ordering::Relaxed);
                        continue;
                    };
                    let t = Texture::parse(&bytes).unwrap();
                    let small = (0..t.header().mip_count).find(|m| t.header().width >> m <= 64).unwrap_or(0);
                    let (_, _, texels) = mip(&t, small).unwrap_or_else(|| panic!("{path}: not decoded to 8 bits"));
                    let (mut z, mut off) = (1.0f32, 0.0f32);
                    for c in &texels {
                        let n = match packing {
                            NormalPacking::AlphaGreen => unpack_normal_alpha_green(*c),
                            _ => unpack_normal_roughness([c[0], c[1], c[2]]).0,
                        };
                        z = z.min(n[2]);
                        off = off.max((n.iter().map(|v| v * v).sum::<f32>().sqrt() - 1.0).abs());
                    }
                    let score = if *packing == NormalPacking::HemiOctRoughness { score(&t) } else { Score::default() };
                    rows.lock().unwrap().push(Row {
                        texture: path.to_string(),
                        format: t.header().format.name().unwrap_or("?"),
                        groups: groups.clone(),
                        score,
                        z,
                        off,
                    });
                }
            });
        }
    });
    let mut rows = rows.into_inner().unwrap();
    rows.sort_by(|a, b| a.texture.cmp(&b.texture));
    println!("{} normal textures, {} not shipped", list.len(), missing.load(Ordering::Relaxed));
    assert_eq!((list.len(), missing.into_inner()), (3150, 0));
    let (z, off) = rows.iter().fold((1.0f32, 0.0f32), |(z, o), r| (z.min(r.z), o.max(r.off)));
    println!("lowest z {z}, largest distance from unit length {off:e}");
    assert!(z >= 0.0 && off < 1e-6);

    // One hero texture's mips follow no reading (rms about 9): BC7 noise, its blue being a busy roughness map. On the
    // deciding texels it differs by 8.8 levels from its sibling of the same source, which follows this packing.
    const FOLLOWS_NONE: &str = "models/heroes_staging/shiv/materials/shiv_head_normal_psd_5419b64.vtex";
    // Textures, decided, won by this packing; most this packing may be off and least the next best must be worse, as medians.
    let groups = [("hero pbr", [677, 108, 107], 4.5, 1.4), ("other pbr", [1726, 531, 525], 4.6, 1.3), ("environment and others", [774, 228, 222], 4.6, 1.2)];
    for (group, counts, off, margin) in groups {
        let all: Vec<&Row> = rows.iter().filter(|r| r.groups.contains(group)).collect();
        let decided: Vec<&Row> = all.iter().copied().filter(|r| r.score.texels >= 200).collect();
        println!("\n{group}: {} textures, {} decided, by {} texels", all.len(), decided.len(), decided.iter().map(|r| r.score.texels).sum::<usize>());
        for (k, name) in READINGS.iter().enumerate() {
            let v = sorted(decided.iter().map(|r| r.score.rms()[k]));
            println!("  {name:<30} rms min {:.3} median {:.3} max {:.3}", v[0], v[v.len() / 2], v[v.len() - 1]);
        }
        let margins = sorted(decided.iter().map(|r| r.score.margin()));
        let lost: Vec<&Row> = decided.iter().copied().filter(|r| r.score.margin() <= 1.0).collect();
        println!(
            "  next best over this: min {:.3} median {:.3}; this wins {} of {}",
            margins[0],
            margins[margins.len() / 2],
            decided.len() - lost.len(),
            decided.len()
        );
        for r in &lost {
            println!("    not {}: {} texels, rms {:.3?}", r.texture, r.score.texels, r.score.rms());
        }
        assert_eq!([all.len(), decided.len(), decided.len() - lost.len()], counts, "{group}");
        let mine = sorted(decided.iter().map(|r| r.score.rms()[0]));
        assert!(mine[mine.len() / 2] < off && margins[margins.len() / 2] > margin && margins[0] > 0.93, "{group}");
        if group == "hero pbr" {
            assert_eq!(lost.iter().map(|r| r.texture.as_str()).collect::<Vec<_>>(), [FOLLOWS_NONE]);
        }
    }

    // Stored without block compression, so only the rounding to bytes is left.
    let exact: Vec<&Row> = rows.iter().filter(|r| r.format == "RGBA8888" && r.score.texels >= 200).collect();
    for r in &exact {
        println!("\n{} {}: {} texels, {} within one level, rms {:.3?}", r.format, r.texture, r.score.texels, r.score.close, r.score.rms());
    }
    assert_eq!(exact.len(), 1);
    assert!(exact[0].score.rms()[0] < 0.5 && exact[0].score.margin() > 10.0 && exact[0].score.texels - exact[0].score.close <= 5);
}

fn sorted(v: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut v: Vec<f64> = v.collect();
    v.sort_by(f64::total_cmp);
    v
}
