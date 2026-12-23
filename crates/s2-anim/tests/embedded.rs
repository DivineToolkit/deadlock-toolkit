//! The older animations embedded in game models: every animation decodes every frame with unit rotations, and
//! where a hero also has a compiled clip of the same name, the two are compared bone by bone through names.
//!
//! cargo test -p s2-anim --release --test embedded -- --ignored --nocapture --test-threads 1

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use s2_anim::{Clip, EmbeddedAnimations, Skeleton, Transform};
use s2_model::Model;
use s2_resource::{FourCC, Resource};
use s2_testkit::{Corpus, Filter, Report};

#[derive(Default)]
struct Census(BTreeMap<String, u64>);

impl Census {
    fn add(&mut self, k: impl Into<String>, n: u64) {
        *self.0.entry(k.into()).or_default() += n;
    }
}

#[derive(Default)]
struct Spread(Vec<f64>);

impl Spread {
    fn summary(&mut self) -> String {
        if self.0.is_empty() {
            return "none".into();
        }
        self.0.sort_by(f64::total_cmp);
        let q = |p: f64| self.0[((self.0.len() - 1) as f64 * p) as usize];
        format!("n {} median {:.4} 90% {:.4} 99% {:.4} max {:.4}", self.0.len(), q(0.5), q(0.9), q(0.99), q(1.0))
    }
}

fn angle(a: [f32; 4], b: [f32; 4]) -> f64 {
    let a = a.map(f64::from);
    let b = [-b[0], -b[1], -b[2], b[3]].map(f64::from);
    let x = a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1];
    let y = a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0];
    let z = a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3];
    2.0 * (x * x + y * y + z * z).sqrt().min(1.0).asin().to_degrees()
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f64 {
    (0..3).map(|i| f64::from(a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

fn stem(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.strip_suffix(".vnmclip_c").unwrap_or(file)
}

fn dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

#[derive(Default)]
struct Compare {
    pairs: Report,
    rot: Spread,
    pos: Spread,
    per_pair: Spread,
    // Worst rotation per pair without the bones named in `bad`.
    per_pair_rest: Spread,
    bad: BTreeMap<String, u64>,
    kinds: BTreeMap<&'static str, u64>,
    share: Spread,
    shown: usize,
}

// Helper bones a compiled skeleton places or drives on its own (IK targets, offsets, attachment and weapon helpers).
fn helper(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["iktarget", "offset", "attach", "weapon", "root_motion", "pelvis", "ik_"].iter().any(|h| n.contains(h))
}

// One embedded animation against a compiled clip of the same name, bone names matched without case.
fn compare(c: &mut Compare, model: &str, e: &EmbeddedAnimations, anim: usize, clip_path: &str, clip: &Clip, skel: &Skeleton) {
    let a = &e.animations()[anim];
    if a.frame_count != clip.frame_count() {
        return c.pairs.fail("same frame count", model, &format!("{}: {} embedded frames, {} in {clip_path}", a.name, a.frame_count, clip.frame_count()));
    }
    c.pairs.pass("same frame count");
    let tracks = skel.track_order(e.bones().iter().map(|b| b.name.as_str()));
    let mut worst = 0.0f64;
    let mut seen: Vec<(String, f64)> = Vec::new();
    let (mut close, mut total) = (0u64, 0u64);
    for f in 0..a.frame_count {
        let (Ok(ep), Ok(cp)) = (e.pose(anim, f), clip.frame(f)) else { return c.pairs.fail("decodes", model, "a frame does not decode") };
        for (b, t) in tracks.iter().enumerate() {
            let Some(t) = *t else { continue };
            // The root's frame carries motion the compiled clip keeps apart; compare the rest.
            if e.bones()[b].parent.is_none() {
                continue;
            }
            let (x, y): (&Transform, &Transform) = (&ep[b], &cp[t]);
            let r = angle(x.rotation, y.rotation);
            let p = dist(x.translation, y.translation);
            c.rot.0.push(r);
            c.pos.0.push(p);
            worst = worst.max(r);
            if r > 1.0 {
                seen.push((e.bones()[b].name.to_ascii_lowercase(), r));
            }
            total += 1;
            if r <= 0.05 && p <= 0.01 {
                close += 1;
            } else if !helper(&e.bones()[b].name) {
                seen.push((format!("~{}", e.bones()[b].name.to_ascii_lowercase()), r));
            }
        }
    }
    c.per_pair.0.push(worst);
    let mut names: Vec<String> = seen.iter().map(|(n, _)| n.clone()).collect();
    names.sort();
    names.dedup();
    for n in &names {
        *c.bad.entry(n.clone()).or_default() += 1;
    }
    let parents: Vec<&str> = ["root_motion", "pelvis"].to_vec();
    let rest = seen.iter().filter(|(n, _)| !parents.contains(&n.as_str())).map(|(_, r)| *r).fold(0.0, f64::max);
    c.per_pair_rest.0.push(rest);
    c.share.0.push(close as f64 / total.max(1) as f64);
    let off_body = seen.iter().any(|(n, _)| n.starts_with('~'));
    let kind = if close == total {
        "every bone within 0.05 degrees and 0.01 units"
    } else if !off_body {
        "every bone but helpers within 0.05 degrees and 0.01 units"
    } else {
        "body bones differ"
    };
    *c.kinds.entry(kind).or_default() += 1;
    if worst > 1.0 && c.shown < 8 {
        c.shown += 1;
        println!("  {model} {}: worst bone rotation {worst:.3} degrees against {clip_path}", a.name);
    }
}

/// Offsets and whole poses among the game's stored clips, which their names do not tell apart.
#[test]
#[ignore = "reads the installed game"]
fn the_games_stored_offsets_are_told_from_whole_poses() {
    let Some(corpus) = Corpus::open() else { return };
    let game = corpus.install().game_vpk();
    let (mut stored, mut offsets) = (0, 0);
    let mut named = BTreeMap::new();
    corpus.for_each(&Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None }, |item| {
        let Ok(Some(all)) = EmbeddedAnimations::parse(item.bytes) else { return };
        if item.archive != game {
            return;
        }
        for (i, a) in all.animations().iter().enumerate() {
            let is = all.holds_offsets(i);
            (stored, offsets) = (stored + 1, offsets + usize::from(is));
            if item.path == "models/heroes_staging/haze/haze.vmdl_c" {
                named.insert(a.name.trim_start_matches('@').to_owned(), is);
            }
        }
    });
    println!("{offsets} of {stored} stored clips are offsets");
    // The game at build 27545739.
    assert_eq!((stored, offsets), (15_066, 2_497));
    for name in ["loco_lean_n", "zipline_swing_additive", "flinch_melee_left_add", "invis_run_lean_center"] {
        assert_eq!(named.get(name), Some(&true), "{name}");
    }
    for name in ["zipline_swing_additive_overlap_center_null", "invis_run_lean_center_null", "primary_stand_idle_lean_r", "primary_idle"] {
        assert_eq!(named.get(name), Some(&false), "{name}");
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_embedded_animation_decodes_and_meets_its_clip() {
    let Some(corpus) = Corpus::open() else { return };
    let start = Instant::now();
    // Compiled clips by (folder of the hero, name) and skeletons by name.
    let mut clips: HashMap<String, Vec<(String, Vec<u8>)>> = HashMap::new();
    let mut skels: HashMap<String, Skeleton> = HashMap::new();
    corpus.for_each(&Filter { extensions: vec!["vnmclip_c".into(), "vnmskel_c".into()], every_nth: 1, max_per_extension: None }, |item| {
        if item.extension == "vnmskel_c" {
            if let Ok(s) = Skeleton::parse(item.bytes) {
                skels.insert(s.id().to_string(), s);
            }
        } else if !item.path.ends_with("+non_additive.vnmclip_c") {
            clips.entry(stem(item.path).to_ascii_lowercase()).or_default().push((item.path.to_string(), item.bytes.to_vec()));
        }
    });
    let (mut read, mut decode) = (Report::default(), Report::default());
    let mut census = Census::default();
    let mut unit = 0.0f64;
    let (mut frames, mut samples) = (0u64, 0u64);
    let mut cmp = Compare::default();
    let (mut bind_rot, mut bind_pos, mut key_rot) = (Spread::default(), Spread::default(), Spread::default());
    corpus.for_each(&Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None }, |item| {
        let e = match EmbeddedAnimations::parse(item.bytes) {
            Ok(Some(e)) => e,
            Ok(None) => return,
            Err(err) => return read.fail("vmdl_c", item.path, &err.to_string()),
        };
        read.pass("vmdl_c");
        census.add("models with embedded animations", 1);
        if item.path.starts_with("models/heroes") {
            census.add("hero models with embedded animations", 1);
        }
        // The blocks found by kind are the ones CTRL names.
        let res = Resource::parse(item.bytes).unwrap();
        let model = Model::parse(item.bytes).unwrap();
        let by_ctrl = model.ctrl().and_then(|c| c.animation.as_ref()).map(|a| (a.anim_block, a.group_block));
        let by_kind = (res.find(FourCC::ANIM).map(|x| x.0 as i32), res.find(FourCC::AGRP).map(|x| x.0 as i32));
        census.add(format!("ANIM and AGRP are the blocks CTRL names: {}", by_ctrl.map(|(a, g)| (Some(a), Some(g))) == Some(by_kind)), 1);
        // Segments hold exactly their block's frames.
        for (i, a) in e.animations().iter().enumerate() {
            census.add("animations", 1);
            let mut next = 0u32;
            let (mut covered, mut shared) = (true, true);
            for (k, b) in a.blocks.iter().enumerate() {
                covered &= b.start == next;
                shared &= if k == 0 { b.start == 0 } else { b.start + 1 == next };
                next = b.end + 1;
            }
            let ends = next == a.frame_count;
            census.add(
                format!(
                    "{} blocks: back to back {}, each starting at the previous end {}",
                    if a.blocks.len() > 1 { "several" } else { "one" },
                    covered && ends,
                    shared && ends
                ),
                1,
            );
            let mut ok = true;
            for f in 0..a.frame_count {
                match e.frame(i, f) {
                    Ok(s) => {
                        frames += 1;
                        for x in &s {
                            if let Some(q) = x.rotation {
                                samples += 1;
                                let l = q.iter().map(|c| f64::from(*c).powi(2)).sum::<f64>().sqrt();
                                unit = unit.max((l - 1.0).abs());
                            }
                        }
                    }
                    Err(err) => {
                        ok = false;
                        decode.fail("animation", item.path, &format!("{} frame {f}: {err}", a.name));
                        break;
                    }
                }
            }
            if ok {
                decode.pass("animation");
            }
        }
        for s in e.segments() {
            census.add(format!("decoder {} on channel {}", s.decoder, e.channels()[s.channel].variable), 1);
        }
        // Against compiled clips of the same name in the model's folder tree.
        let folder = dir(item.path);
        let hero_root = folder.split('/').take(3).collect::<Vec<_>>().join("/");
        for (i, a) in e.animations().iter().enumerate() {
            let Some(list) = clips.get(&a.name.to_ascii_lowercase()) else { continue };
            let Some((path, bytes)) = list.iter().find(|(p, _)| p.starts_with(&hero_root)) else { continue };
            let clip = Clip::parse(bytes).unwrap();
            if clip.is_additive() {
                census.add("same-name clip is additive (skipped)", 1);
                continue;
            }
            let Some(skel) = skels.get(clip.skeleton()) else { continue };
            compare(&mut cmp, item.path, &e, i, path, &clip, skel);
        }
        // Frame 0 of the reference-like animations against the model's bind pose and the decode key.
        let bones = model.skeleton().unwrap_or_default();
        for (i, a) in e.animations().iter().enumerate() {
            if !["ref", "bindpose", "bind_pose"].contains(&a.name.to_ascii_lowercase().as_str()) {
                continue;
            }
            let Ok(p) = e.pose(i, 0) else { continue };
            for (b, k) in e.bones().iter().enumerate() {
                key_rot.0.push(angle(p[b].rotation, k.pose.rotation));
                if let Some(m) = bones.iter().find(|m| m.name.eq_ignore_ascii_case(&k.name)) {
                    bind_rot.0.push(angle(p[b].rotation, m.rotation));
                    bind_pos.0.push(dist(p[b].translation, m.position));
                }
            }
        }
    });
    read.print();
    decode.print();
    cmp.pairs.print();
    for (k, v) in &census.0 {
        println!("{v:>10}  {k}");
    }
    println!("{frames} frames, {samples} rotations, largest |length - 1| {unit:.3e}");
    println!("embedded against compiled clip, per bone and frame, rotation degrees: {}", cmp.rot.summary());
    println!("embedded against compiled clip, per bone and frame, translation units: {}", cmp.pos.summary());
    println!("embedded against compiled clip, worst bone rotation per pair: {}", cmp.per_pair.summary());
    println!("same, without root_motion and pelvis: {}", cmp.per_pair_rest.summary());
    for (k, v) in &cmp.kinds {
        println!("{v:>6} pairs: {k}");
    }
    println!("share of bone samples within 0.05 degrees and 0.01 units, per pair: {}", cmp.share.summary());
    let mut bad: Vec<(&String, &u64)> = cmp.bad.iter().filter(|(n, _)| !n.starts_with('~')).collect();
    bad.sort_by(|a, b| b.1.cmp(a.1));
    for (n, k) in bad.iter().take(20) {
        println!("  bone {n} over 1 degree in {k} pairs");
    }
    println!("ref/bindpose frame 0 against the model's bind pose: rotation {}", bind_rot.summary());
    println!("ref/bindpose frame 0 against the model's bind pose: translation {}", bind_pos.summary());
    println!("ref/bindpose frame 0 against the decode key's pose: rotation {}", key_rot.summary());
    println!("in {:.1?}", start.elapsed());
    read.assert_all_pass();
    decode.assert_all_pass();
    assert!(unit < 1e-4);
}
