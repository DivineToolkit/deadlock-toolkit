//! Write side over every game clip: (a) each clip re-encoded from its own decoded poses with its own settings gives
//! its words and its file again; (b) with the crate's own settings, how many come out identical and how far the
//! rest are; (c) the additive check on re-encoded clips; (d) `additive_delta` against the additive clips as shipped.
//!
//! cargo test -p s2-anim --release --test write -- --ignored --nocapture --test-threads 1

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use s2_anim::{additive_delta, compress, dropped_component, encode_frames, encode_rotation_dropping, Clip, Range, Track, Transform};
use s2_testkit::{Corpus, Filter, Report};

fn only(ext: &str) -> Filter {
    Filter { extensions: vec![ext.into()], every_nth: 1, max_per_extension: None }
}

#[derive(Default)]
struct Census(BTreeMap<String, u64>);

impl Census {
    fn add(&mut self, k: impl Into<String>, n: u64) {
        *self.0.entry(k.into()).or_default() += n;
    }

    fn print(&self) {
        for (k, v) in &self.0 {
            println!("{v:>12}  {k}");
        }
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
        format!("n {} median {:.5} 90% {:.5} 99% {:.5} max {:.5}", self.0.len(), q(0.5), q(0.9), q(0.99), q(1.0))
    }
}

fn words(data: &[u8]) -> Vec<u16> {
    data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect()
}

// 2 asin of the vector part of a * conj(b), in f64: no acos noise near 0.
fn angle(a: [f32; 4], b: [f32; 4]) -> f64 {
    let a = a.map(f64::from);
    let b = [-b[0], -b[1], -b[2], b[3]].map(f64::from);
    let x = a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1];
    let y = a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0];
    let z = a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3];
    2.0 * (x * x + y * y + z * z).sqrt().min(1.0).asin().to_degrees()
}

fn qmul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
}

fn conj(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

// (a): pure encoder words against the file, and the rotations where they differ.
fn gate_a(c: &Clip, frames: &[Vec<Transform>], census: &mut Census) -> bool {
    let Ok((data, _)) = encode_frames(frames, c.tracks(), |_, _| None) else {
        census.add("(a) the encoder refuses the clip's own poses", 1);
        return false;
    };
    let (mine, file) = (words(&data), words(c.pose_data()));
    if mine == file {
        return true;
    }
    let mut at = 0;
    for pose in frames {
        for (t, x) in c.tracks().iter().zip(pose) {
            if !t.rotation_static {
                if mine[at..at + 3] != file[at..at + 3] {
                    let stored = [file[at], file[at + 1], file[at + 2]];
                    let d = dropped_component(stored);
                    let strict = (0..4).all(|i| i == d || x.rotation[i].abs() < x.rotation[d].abs());
                    let forced = encode_rotation_dropping(x.rotation, d) == stored;
                    census.add(
                        format!("(a) rotation differs: stored component strictly largest after decode {strict}, same words when it is dropped {forced}"),
                        1,
                    );
                }
                at += 3;
            }
            for (animated, n) in [(!t.translation_static, 3), (!t.scale_static, 1)] {
                if animated {
                    if mine[at..at + n] != file[at..at + n] {
                        census.add("(a) translation or scale words differ", 1);
                    }
                    at += n;
                }
            }
        }
    }
    false
}

fn same_range(a: Range, b: Range) -> bool {
    a.start.to_bits() == b.start.to_bits() && a.length.to_bits() == b.length.to_bits()
}

// (b): how the crate's settings differ from the file's.
fn setting_diffs(mine: &[Track], file: &[Track], census: &mut Census) {
    for (m, f) in mine.iter().zip(file) {
        if m.rotation_static != f.rotation_static {
            census.add(format!("(b) rotation static: file {} crate {}", f.rotation_static, m.rotation_static), 1);
        } else if m.rotation_static && m.constant_rotation.map(f32::to_bits) != f.constant_rotation.map(f32::to_bits) {
            census.add("(b) static rotation constant differs", 1);
        }
        if m.translation_static != f.translation_static {
            census.add(format!("(b) translation static: file {} crate {}", f.translation_static, m.translation_static), 1);
        } else {
            for i in 0..3 {
                if !same_range(m.translation[i], f.translation[i]) {
                    let why = if m.translation[i].start.to_bits() != f.translation[i].start.to_bits() { "start" } else { "length" };
                    census.add(format!("(b) translation range {why} differs (static {})", m.translation_static), 1);
                }
            }
        }
        if m.scale_static != f.scale_static {
            census.add(format!("(b) scale static: file {} crate {}", f.scale_static, m.scale_static), 1);
        } else if !same_range(m.scale, f.scale) {
            census.add("(b) scale range differs", 1);
        }
    }
}

// (d): one shipped additive clip against `additive_delta` of its source over the reference its first frame implies.
#[derive(Default)]
struct Deltas {
    pairs: u64,
    rotation: f64,
    translation: f64,
    scale: f64,
    samples: u64,
    zero_scale: u64,
    // Samples a scale stored as a ratio would miss by more than 0.01.
    ratio_off: u64,
}

fn gate_d(d: &mut Deltas, clip: &Clip, src: &Clip) -> s2_anim::Result<()> {
    let (add, src) = (clip.frames()?, src.frames()?);
    let reference: Vec<Transform> = src[0]
        .iter()
        .zip(&add[0])
        .map(|(s, a)| Transform {
            translation: [0, 1, 2].map(|k| s.translation[k] - a.translation[k]),
            scale: s.scale - a.scale,
            rotation: qmul(s.rotation, conj(a.rotation)),
        })
        .collect();
    let mine: Vec<Vec<Transform>> = src.iter().map(|pose| reference.iter().zip(pose).map(|(r, p)| additive_delta(r, p)).collect()).collect();
    for ((a, m), s) in add.iter().flatten().zip(mine.iter().flatten()).zip(src.iter().flatten()) {
        d.rotation = d.rotation.max(angle(a.rotation, m.rotation));
        d.translation = (0..3).map(|k| f64::from((a.translation[k] - m.translation[k]).abs())).fold(d.translation, f64::max);
        d.scale = d.scale.max(f64::from((a.scale - m.scale).abs()));
        d.samples += 1;
        d.zero_scale += u64::from(a.scale == 0.0);
        d.ratio_off += u64::from((a.scale - s.scale).abs() > 0.01);
    }
    let mut again = clip.clone();
    again.set_poses(&mine)?;
    d.pairs += 1;
    Ok(())
}

#[test]
#[ignore = "reads the installed game"]
fn every_clip_re_encodes_from_its_poses() {
    let Some(corpus) = Corpus::open() else { return };
    let start = Instant::now();
    let (mut a, mut b) = (Report::default(), Report::default());
    let mut census = Census::default();
    let (mut rot_err, mut tr_steps, mut tr_abs) = (Spread::default(), Spread::default(), Spread::default());
    let mut additive: HashMap<String, Vec<Vec<Transform>>> = HashMap::new();
    let mut shipped: HashMap<String, Clip> = HashMap::new();
    let mut shown = 0;
    corpus.for_each(&only("vnmclip_c"), |item| {
        let clip = Clip::parse(item.bytes).unwrap();
        let frames = clip.frames().unwrap();
        census.add("clips", 1);
        // (a) the compiler's encoder alone, then through the editing API (stored words kept where they decode exactly).
        if gate_a(&clip, &frames, &mut census) {
            a.pass("words from the encoder alone");
        } else {
            a.fail("words from the encoder alone", item.path, "rotation words differ");
        }
        let mut own = clip.clone();
        match own.set_poses_with(&frames, clip.tracks().to_vec()).and_then(|()| own.to_bytes()) {
            Ok(x) if x == item.bytes => a.pass("file through set_poses_with"),
            Ok(_) => a.fail("file through set_poses_with", item.path, "bytes differ"),
            Err(e) => a.fail("file through set_poses_with", item.path, &e.to_string()),
        }
        // (b) the crate's settings.
        let mine = compress(&frames).unwrap();
        let same_settings = mine == clip.tracks();
        if same_settings {
            b.pass("settings");
        } else {
            b.fail("settings", item.path, "settings differ");
            setting_diffs(&mine, clip.tracks(), &mut census);
        }
        let (data, _) = encode_frames(&frames, &mine, |_, _| None).unwrap();
        if data == clip.pose_data() {
            b.pass("words, fresh encode");
        } else {
            b.fail("words, fresh encode", item.path, "words differ");
        }
        let mut fresh = clip.clone();
        fresh.set_poses(&frames).unwrap();
        let bytes = fresh.to_bytes().unwrap();
        if bytes == item.bytes {
            b.pass("file through set_poses");
        } else {
            b.fail("file through set_poses", item.path, "bytes differ");
        }
        // Decoded difference against the file, in quantisation steps of the larger range.
        let back = Clip::parse(&bytes).unwrap();
        let (mut worst_step, mut worst_abs) = (0.0f64, 0.0f64);
        for (f, pose) in frames.iter().enumerate() {
            let got = back.frame(f as u32).unwrap();
            for (t, (x, y)) in pose.iter().zip(&got).enumerate() {
                rot_err.0.push(angle(x.rotation, y.rotation));
                let (k, m) = (&clip.tracks()[t], &mine[t]);
                for i in 0..3 {
                    let step = f64::from(k.translation[i].length.max(m.translation[i].length)) / 65535.0;
                    let d = f64::from((x.translation[i] - y.translation[i]).abs());
                    // A channel either side calls static moves less than 1e-4: measure it in units.
                    if k.translation_static || m.translation_static {
                        worst_abs = worst_abs.max(d);
                    } else if step > 0.0 {
                        worst_step = worst_step.max(d / step);
                    }
                }
            }
        }
        tr_steps.0.push(worst_step);
        tr_abs.0.push(worst_abs);
        // Does every animated axis use the whole window (words 0 and 65535)? Only if the compiler's range was the clip's.
        let w = words(clip.pose_data());
        let per = clip.tracks().iter().map(Track::words).sum::<usize>();
        for (t, k) in clip.tracks().iter().enumerate() {
            if k.translation_static {
                continue;
            }
            let base = k.read_offset as usize + if k.rotation_static { 0 } else { 3 };
            for i in 0..3 {
                if k.translation[i].length == s2_anim::FLAT_LENGTH {
                    continue;
                }
                let vals: Vec<u16> = (0..frames.len()).map(|f| w[f * per + base + i]).collect();
                let full = vals.iter().min() == Some(&0) && vals.iter().max() == Some(&65535);
                census.add(format!("animated translation axes using words 0 and 65535: {full}"), 1);
            }
            let _ = t;
        }
        if worst_step > 1.0 && shown < 10 {
            shown += 1;
            println!("  {}: translation off by {worst_step:.3} steps", item.path);
        }
        if clip.is_additive() || item.path.ends_with("+non_additive.vnmclip_c") {
            additive.insert(item.path.to_string(), (0..back.frame_count()).map(|f| back.frame(f).unwrap()).collect());
            shipped.insert(item.path.to_string(), clip.clone());
        }
        // Root motion with one transform: is it the root track at frame 0?
        let rm = clip.root_motion();
        if rm.transforms.len() == 1 && clip.frame_count() > 1 {
            census.add(format!("single root motion transform is the root's frame 0: {}", rm.transforms[0] == frames[0][0]), 1);
            if shown < 13 && rm.transforms[0] != frames[0][0] {
                shown += 1;
                println!("  {}: root motion {:?} root frame 0 {:?}", item.path, rm.transforms[0], frames[0][0]);
            }
        }
    });
    // (c) implied additive reference on the re-encoded pairs: one constant pose per pair under base * delta.
    let mut implied = Spread::default();
    let mut pairs = 0;
    let mut deltas = Deltas::default();
    let mut keys: Vec<&String> = additive.keys().filter(|p| !p.ends_with("+non_additive.vnmclip_c")).collect();
    keys.sort();
    for path in keys {
        let Some(src) = additive.get(&format!("{}+non_additive.vnmclip_c", path.trim_end_matches("_c"))) else { continue };
        let add = &additive[path];
        if add.len() == src.len() {
            gate_d(&mut deltas, &shipped[path], &shipped[&format!("{}+non_additive.vnmclip_c", path.trim_end_matches("_c"))]).unwrap();
        }
        if add.len() != src.len() || add.len() < 2 {
            continue;
        }
        pairs += 1;
        let mut worst = 0.0f64;
        let r0: Vec<([f32; 4], [f32; 3])> = (0..add[0].len())
            .map(|i| (qmul(src[0][i].rotation, conj(add[0][i].rotation)), [0, 1, 2].map(|k| src[0][i].translation[k] - add[0][i].translation[k])))
            .collect();
        for (d, s) in add.iter().zip(src) {
            for i in 0..d.len() {
                let q = qmul(s[i].rotation, conj(d[i].rotation));
                let t = [0, 1, 2].map(|k| s[i].translation[k] - d[i].translation[k]);
                let dt = (0..3).map(|k| f64::from(t[k] - r0[i].1[k]).abs()).fold(0.0, f64::max);
                worst = worst.max(angle(q, r0[i].0)).max(dt);
            }
        }
        implied.0.push(worst);
    }
    a.print();
    b.print();
    census.print();
    println!("(b) rotation difference after re-encode, degrees: {}", rot_err.summary());
    println!("(b) worst translation difference per clip, in steps of the larger range: {}", tr_steps.summary());
    println!("(b) worst translation difference per clip where either side is static, units: {}", tr_abs.summary());
    let under = implied.0.iter().filter(|&&w| w < 1.0).count();
    println!("(c) re-encoded additive pairs (multi-frame): {pairs}; implied reference constant within 1: {under}; worst per pair: {}", implied.summary());
    println!(
        "(d) additive_delta against {} shipped additive clips: rotation within {:.5} degrees, translation {:.5}, scale {:.6}; {} of {} samples store scale 0; a ratio would miss {}",
        deltas.pairs, deltas.rotation, deltas.translation, deltas.scale, deltas.zero_scale, deltas.samples, deltas.ratio_off
    );
    println!("in {:.1?}", start.elapsed());
    assert!(deltas.pairs > 0 && deltas.ratio_off > 0);
    assert!(deltas.rotation < 0.05 && deltas.translation < 0.01 && deltas.scale < 1e-4);
}
