//! Every sound and sound event file of the installed game.
//!
//! cargo test -p s2-sound --release --all-features --test corpus -- --ignored --nocapture --test-threads 1

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::collections::BTreeMap;
use std::time::Instant;

use s2_sound::{duration_of, Sound};
use s2_testkit::{Corpus, Filter, Report};

#[derive(Default)]
struct Census(BTreeMap<String, usize>);

impl Census {
    fn add(&mut self, k: impl Into<String>) {
        *self.0.entry(k.into()).or_default() += 1;
    }

    fn print(&self, title: &str) {
        println!("{title}:");
        for (k, n) in &self.0 {
            println!("  {n:>8}  {k}");
        }
    }
}

const WIRE_FIELDS: [&str; 8] = ["m_nFormat", "m_nRate", "m_nChannels", "m_nSampleCount", "m_flDuration", "m_nStreamingSize", "m_nLoopStart", "m_nLoopEnd"];

/// A header field's value class (the constants 0, 1 and -1 apart) and its stored wire type.
fn wire_of(doc: &s2_kv3::Document, key: &str) -> Option<(String, s2_kv3::WireType)> {
    let n = doc.get(&format!("m_vSound.{key}").parse().unwrap())?;
    let class = match n.as_f64() {
        Some(v) if v == 0.0 || v == 1.0 || v == -1.0 => format!("{v}"),
        Some(v) if v < 0.0 => "negative".to_string(),
        Some(_) => "other".to_string(),
        None => "text".to_string(),
    };
    Some((class, n.ty))
}

fn sounds(every_nth: usize) -> Filter {
    Filter { extensions: vec!["vsnd_c".into()], every_nth, ..Filter::default() }
}

/// Task 1: parse, typed header, write back; census of the fields.
#[test]
#[ignore = "reads the installed game"]
fn sounds_rebuild_byte_for_byte() {
    let Some(corpus) = Corpus::open() else { return };
    let start = Instant::now();
    let (mut same, mut info) = (Report::default(), Report::default());
    let mut c = Census::default();
    let mut bytes = 0u64;
    corpus.for_each(&sounds(1), |item| {
        bytes += item.bytes.len() as u64;
        let s = match Sound::parse(item.bytes) {
            Ok(s) => s,
            Err(e) => return same.fail("parse", item.path, &e.to_string()),
        };
        match s.to_bytes() {
            Ok(b) if b == item.bytes => same.pass("vsnd_c"),
            Ok(_) => same.fail("vsnd_c", item.path, "bytes differ"),
            Err(e) => same.fail("vsnd_c", item.path, &e.to_string()),
        }
        c.add(format!("class {}", s.class()));
        if !s.has_stream() {
            let refs = s.references().map(|r| r.len()).unwrap_or(usize::MAX);
            c.add(format!("no stream: {} references", refs.min(9)));
            match s.info() {
                Ok(i) if i.sample_count == 0 && i.streaming_size == 0 && i.rate == 0 => info.pass("other"),
                Ok(i) => info.fail("other", item.path, &format!("{i:?}")),
                Err(e) => info.fail("other", item.path, &e.to_string()),
            }
            return;
        }
        let i = match s.info() {
            Ok(i) => i,
            Err(e) => return info.fail("default", item.path, &e.to_string()),
        };
        let group = format!("default/{}", i.format);
        if i.streaming_size as usize != s.stream().len() {
            return info.fail(&group, item.path, "streaming size is not the stream length");
        }
        if i.duration != duration_of(i.sample_count, i.rate) {
            let alt = f64::from(i.sample_count as f32 / i.rate as f32);
            return info.fail(&group, item.path, if i.duration == alt { "duration is f32 count / f32 rate" } else { "duration rule" });
        }
        info.pass(&group);
        c.add(format!("{} {} Hz {} ch", i.format, i.rate, i.channels));
        let ch_ty = s.ctrl().get(&"m_vSound.m_nChannels".parse().unwrap()).map(|n| format!("{:?}", n.ty)).unwrap_or_default();
        c.add(format!("channels stored as {ch_ty}"));
        let keys: Vec<&str> = s.ctrl().get(&"m_vSound".parse().unwrap()).map(|n| n.members().map(|(k, _)| k).collect()).unwrap_or_default();
        c.add(format!("key order {}", if keys.first() == Some(&"m_Sentences") { "older" } else { "newer" }));
        let lp = if i.loop_start < 0 {
            format!("one-shot, end {}", if i.loop_end == 0 { "0" } else { "set" })
        } else if i.loop_end == 0 {
            "loop, no end".into()
        } else if i.loop_end as i64 == i.sample_count as i64 - 1 {
            "loop, end count-1".into()
        } else if (i.loop_end as u32) < i.sample_count {
            "loop, end below count-1".into()
        } else {
            "loop, end >= count".into()
        };
        c.add(lp);
        match s.envelope() {
            Ok(Some(e)) => {
                c.add(format!("envelope {} {} ms", e.mode, e.window_ms));
                let n = (i.duration * 1000.0 / e.window_ms).floor() as usize;
                c.add(format!("envelope points {}", if e.points.len() == n { "floor(duration/window)" } else { "other" }));
                c.add(format!("envelope domain max {}", if e.domain_max[0] == i.duration { "= duration" } else { "other" }));
            }
            Ok(None) => c.add("envelope none"),
            Err(e) => c.add(format!("envelope error {e}")),
        }
    });
    same.print();
    info.print();
    c.print("census");
    println!("{bytes} bytes in {:.1?}", start.elapsed());
    same.assert_all_pass();
    info.assert_all_pass();
}

/// Task 2: the stream against the header; every exception to the sample count rule is listed.
#[test]
#[ignore = "reads the installed game"]
fn streams_agree_with_their_headers() {
    let Some(corpus) = Corpus::open() else { return };
    let start = Instant::now();
    let mut r = Report::default();
    let mut c = Census::default();
    corpus.for_each(&sounds(1), |item| {
        let Ok(s) = Sound::parse(item.bytes) else { return r.fail("parse", item.path, "does not parse") };
        if !s.has_stream() {
            return;
        }
        let check = match s.check_stream() {
            Ok(x) => x,
            Err(e) => return r.fail("check", item.path, &e.to_string()),
        };
        let format = s.info().map(|i| i.format.to_string()).unwrap_or_default();
        if let Some(l) = &check.mp3 {
            c.add(format!("{:?} {} kbps first frame", l.first.version, l.first.bitrate));
            match &l.tag {
                None => c.add("no tag frame"),
                Some(t) => {
                    c.add(format!(
                        "tag {} frames field {} bytes field {}",
                        if t.vbr { "Xing" } else { "Info" },
                        match t.frames {
                            Some(n) if n == l.audio_frames() => "= audio frames",
                            Some(_) => "other",
                            None => "absent",
                        },
                        match t.bytes {
                            Some(n) if n as usize == s.stream().len() => "= stream",
                            Some(_) => "other",
                            None => "absent",
                        }
                    ));
                    match &t.lame {
                        None => c.add("no LAME extension"),
                        Some(x) => {
                            c.add(format!("encoder {:?}", String::from_utf8_lossy(&x.encoder)));
                            c.add(format!("delay {}", x.delay));
                            c.add(format!("lame crc {}", if x.crc_ok { "ok" } else { "bad" }));
                        }
                    }
                }
            }
        }
        if check.issues.is_empty() {
            r.pass(&format);
        } else {
            r.fail(&format, item.path, &format!("{:?}", check.issues));
        }
    });
    r.print();
    c.print("census");
    println!("in {:.1?}", start.elapsed());
    r.assert_all_pass();
}

/// Task 3: every stream put back through the replace path, first into its own sound with every derived
/// field scrambled, gives the original bytes.
#[test]
#[ignore = "reads the installed game"]
fn replacing_a_stream_with_itself_is_identity() {
    use s2_sound::{EnvelopeFrom, Format, Loop, Replace, Stream};
    let Some(corpus) = Corpus::open() else { return };
    let start = Instant::now();
    let (mut plain, mut scrambled, mut encoded) = (Report::default(), Report::default(), Report::default());
    corpus.for_each(&sounds(1), |item| {
        let Ok(original) = Sound::parse(item.bytes) else { return plain.fail("parse", item.path, "does not parse") };
        if !original.has_stream() {
            return;
        }
        let Ok(i) = original.info() else { return plain.fail("info", item.path, "no header") };
        let group = i.format.to_string();
        let stream = match i.format {
            Format::Mp3 => Stream::Mp3(original.stream()),
            Format::Pcm16 => Stream::Pcm16 { data: original.stream(), rate: i.rate, channels: i.channels },
            Format::Pcm8 => Stream::Pcm8 { data: original.stream(), rate: i.rate, channels: i.channels },
            Format::Adpcm => return plain.fail(&group, item.path, "adpcm"),
        };
        let mut s = original.clone();
        match s.replace_stream(stream, &Replace::default()).and_then(|_| s.to_bytes()) {
            Ok(b) if b == item.bytes => plain.pass(&group),
            Ok(_) => plain.fail(&group, item.path, "bytes differ"),
            Err(e) => plain.fail(&group, item.path, &e.to_string()),
        }
        // Through a stream that changes every derived field, then back.
        let mut s = original.clone();
        let other = Stream::Pcm16 { data: &[0, 0, 0, 0], rate: 8000, channels: if i.channels == 1 { 2 } else { 1 } };
        if let Err(e) = s.replace_stream(other, &Replace::new(Loop::OneShot).with_envelope(EnvelopeFrom::Keep)) {
            return scrambled.fail(&group, item.path, &e.to_string());
        }
        let loops = match u32::try_from(i.loop_start) {
            Ok(start) => Loop::Points { start, end: i.loop_end as u32 },
            Err(_) => Loop::OneShot,
        };
        match s.replace_stream(stream, &Replace::new(loops).with_envelope(EnvelopeFrom::Keep)).and_then(|_| s.to_bytes()) {
            Ok(b) if b == item.bytes => scrambled.pass(&group),
            Ok(_) if s.ctrl() == original.ctrl() => scrambled.fail(&group, item.path, "same document, bytes differ"),
            // A channel count of 1 is stored as Int64One (80,220) or UInt32One (724); nothing in the sound says which.
            Ok(_) if s.info().ok() == Some(i) && other_mono_form(s.ctrl(), original.ctrl()) => scrambled.pass("channels 1 in the game's other constant"),
            Ok(_) if s.info().ok() == Some(i) => scrambled.fail(&group, item.path, &wire_diff(s.ctrl(), original.ctrl())),
            Ok(_) => scrambled.fail(&group, item.path, &format!("fields differ: {:?} vs {:?}", s.info().ok(), i)),
            Err(e) => scrambled.fail(&group, item.path, &e.to_string()),
        }
        // The document written fresh, as an edited sound is.
        let res = s2_resource::Resource::parse(item.bytes).unwrap();
        let (_, ctrl) = res.find(s2_resource::FourCC(*b"CTRL")).unwrap();
        match s.ctrl().encode() {
            Ok(b) if b == ctrl => encoded.pass(&group),
            Ok(b) if s2_kv3::payload(&b).ok() == s2_kv3::payload(ctrl).ok() => encoded.fail(&group, item.path, "payload identical, compressed bytes differ"),
            Ok(_) => encoded.fail(&group, item.path, "payload differs"),
            Err(e) => encoded.fail(&group, item.path, &e.to_string()),
        }
    });
    plain.print();
    scrambled.print();
    encoded.print();
    println!("in {:.1?}", start.elapsed());
    plain.assert_all_pass();
    scrambled.assert_all_pass();
}

/// Task 3b: a mono donor given a real stereo stream (and the reverse) gets every changed header field in the
/// wire type the game has for that field and value.
#[test]
#[ignore = "reads the installed game"]
fn changed_header_fields_have_the_games_wire_types() {
    use s2_kv3::WireType;
    use s2_sound::{EnvelopeFrom, Format, Loop, Replace, Stream};
    use std::collections::BTreeMap;
    let Some(corpus) = Corpus::open() else { return };
    // What the game stores per field and value class, and the donors and streams to cross.
    let mut allowed: BTreeMap<(String, String), Vec<WireType>> = BTreeMap::new();
    let (mut mono, mut stereo): (Vec<Sound>, Vec<Sound>) = (Vec::new(), Vec::new());
    let mut seen = [0usize; 2];
    corpus.for_each(&sounds(1), |item| {
        let Ok(s) = Sound::parse(item.bytes) else { return };
        let Ok(i) = s.info() else { return };
        if !s.has_stream() || !i.format.plays() {
            return;
        }
        for k in WIRE_FIELDS {
            if let Some((class, ty)) = wire_of(s.ctrl(), k) {
                let set = allowed.entry((k.to_owned(), class)).or_default();
                if !set.contains(&ty) {
                    set.push(ty);
                }
            }
        }
        // Every 40th mono sound as a donor; the first dozen stereo sounds of each format as streams, and every 400th stereo one as a donor.
        let n = usize::from(i.channels != 1);
        seen[n] += 1;
        let first_dozen = n == 1 && stereo.iter().filter(|x| x.info().is_ok_and(|y| y.format == i.format)).count() < 12;
        if (n == 0 && seen[0] % 40 == 0) || (n == 1 && (seen[1] % 400 == 0 || first_dozen)) {
            if n == 0 {
                mono.push(s)
            } else {
                stereo.push(s)
            }
        }
    });
    let mut r = Report::default();
    let mut pairs = 0;
    for (donors, streams, to) in [(&mono, &stereo, "stereo"), (&stereo, &mono, "mono")] {
        for donor in donors {
            let di = donor.info().unwrap();
            for src in streams.iter().filter(|x| x.info().is_ok_and(|y| y.format != Format::Adpcm)).step_by(7).take(6) {
                let si = src.info().unwrap();
                let stream = match si.format {
                    Format::Mp3 => Stream::Mp3(src.stream()),
                    Format::Pcm16 => Stream::Pcm16 { data: src.stream(), rate: si.rate, channels: si.channels },
                    _ => Stream::Pcm8 { data: src.stream(), rate: si.rate, channels: si.channels },
                };
                let mut s = donor.clone();
                let group = format!("mono/stereo donor to {to}");
                if let Err(e) = s.replace_stream(stream, &Replace::new(Loop::OneShot).with_envelope(EnvelopeFrom::Keep)) {
                    r.fail(&group, "donor", &e.to_string());
                    continue;
                }
                pairs += 1;
                for k in WIRE_FIELDS {
                    let Some((class, ty)) = wire_of(s.ctrl(), k) else { continue };
                    let fits = allowed.get(&(k.to_owned(), class.clone())).is_some_and(|set| set.contains(&ty));
                    if fits {
                        r.pass(&format!("{k} {class}"));
                    } else {
                        r.fail(
                            &format!("{k} {class}"),
                            &format!("{di:?} -> {si:?}"),
                            &format!("{ty:?} is not one of the game's {:?}", allowed.get(&(k.to_owned(), class.clone()))),
                        );
                    }
                }
                // The channel count by the rule: 2 is UInt32, 1 a signed constant.
                let (_, ch) = wire_of(s.ctrl(), "m_nChannels").unwrap();
                let want = if si.channels == 2 { WireType::UInt32 } else { WireType::Int64One };
                if ch == want || (di.channels == si.channels && wire_of(donor.ctrl(), "m_nChannels").map(|x| x.1) == Some(ch)) {
                    r.pass("channels rule");
                } else {
                    r.fail("channels rule", "donor", &format!("{ch:?}, wanted {want:?}"));
                }
            }
        }
    }
    r.print();
    println!("{pairs} donor and stream pairs; mono donors {}, stereo donors {}", mono.len(), stereo.len());
    assert!(pairs > 1000);
    r.assert_all_pass();
}

// Whether the only stored difference is the channel count's constant code (Int64One against UInt32One).
fn other_mono_form(a: &s2_kv3::Document, b: &s2_kv3::Document) -> bool {
    use s2_kv3::WireType::{Int64One, UInt32One};
    let p: s2_kv3::Path = "m_vSound".parse().unwrap();
    let (Some(x), Some(y)) = (a.get(&p), b.get(&p)) else { return false };
    let diffs: Vec<_> = x.members().zip(y.members()).filter(|((_, n), (_, m))| n.ty != m.ty).map(|((k, n), (_, m))| (k, n.ty, m.ty)).collect();
    matches!(diffs[..], [("m_nChannels", Int64One, UInt32One)] | [("m_nChannels", UInt32One, Int64One)])
}

// The first m_vSound field whose stored type differs.
fn wire_diff(a: &s2_kv3::Document, b: &s2_kv3::Document) -> String {
    let p: s2_kv3::Path = "m_vSound".parse().unwrap();
    let (Some(x), Some(y)) = (a.get(&p), b.get(&p)) else { return "no m_vSound".into() };
    for ((k, n), (_, m)) in x.members().zip(y.members()) {
        if n.ty != m.ty {
            return format!("{k} stored as {:?}, the game has {:?} (value {:?})", n.ty, m.ty, m.to_value());
        }
    }
    "same types, other difference".into()
}

/// Task 4: the curve's layout exactly from its levels, and the levels measured on the decoded stream within a
/// tolerance (the compiler measured its source before encoding, so the MP3's coding error remains). The median
/// ratio of stored to measured levels is reported per file.
#[cfg(feature = "decode")]
#[test]
#[ignore = "reads the installed game"]
fn envelopes_follow_the_stream() {
    use s2_sound::{curve, envelope_points, window_samples, EnvelopeMode};
    /// Mean relative difference of the non-zero levels.
    const TOLERANCE: f64 = 0.05;
    let Some(corpus) = Corpus::open() else { return };
    let start = Instant::now();
    let (mut layout, mut shape, mut decoded, mut levels) = (Report::default(), Report::default(), Report::default(), Report::default());
    let mut c = Census::default();
    let mut worst: Vec<(f64, String)> = Vec::new();
    let every = std::env::var("ENVELOPE_EVERY").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    corpus.for_each(&sounds(every), |item| {
        let Ok(s) = Sound::parse(item.bytes) else { return layout.fail("parse", item.path, "does not parse") };
        if !s.has_stream() {
            return;
        }
        let (Ok(i), Ok(Some(e))) = (s.info(), s.envelope()) else { return };
        let group = format!("{} {}ch {}ms", e.mode, i.channels, e.window_ms);
        let win = window_samples(i.rate, e.window_ms).unwrap();
        let ys: Vec<f32> = e.points.iter().map(|p| p.y as f32).collect();
        if e.points.len() as u32 != i.sample_count / win {
            layout.fail(&group, item.path, "point count is not count / window");
        } else if curve(&ys, win, i.rate) != e.points {
            layout.fail(&group, item.path, "x or slopes differ");
        } else if e.domain_max[0] != i.duration || e.domain_min != [0.0, 0.0] || e.domain_max[1] != 1.0 {
            layout.fail(&group, item.path, "domain");
        } else if e.tangents.len() != e.points.len() || e.tangents.iter().any(|t| t.0 != "CURVE_TANGENT_LINEAR" || t.1 != "CURVE_TANGENT_LINEAR") {
            layout.fail(&group, item.path, "tangents");
        } else {
            layout.pass(&group);
        }
        // The saver's layout for the spline and tangents as plain values is the stored one.
        let same = ["m_spline", "m_tangents"].iter().all(|k| {
            let at: s2_kv3::Path = format!("m_pEnvelopeAnalyzer.m_curve.{k}").parse().unwrap();
            let stored = s.ctrl().get(&at).unwrap();
            let fresh = s2_kv3::Node::from_value(&stored.to_value(), s.ctrl().header.version).unwrap();
            fresh.ty == stored.ty && fresh.flag == stored.flag && &fresh.value == stored.value
        });
        if same {
            shape.pass(&group);
        } else {
            shape.fail(&group, item.path, "saver layout differs");
        }
        let pcm = match s.decode() {
            Ok(p) if p.frames() == i.sample_count as usize && p.rate == i.rate && p.channels == i.channels => {
                decoded.pass(&group);
                p
            }
            Ok(p) => return decoded.fail(&group, item.path, &format!("{} frames {} Hz {} ch", p.frames(), p.rate, p.channels)),
            Err(err) => return decoded.fail(&group, item.path, &err.to_string()),
        };
        let mode = EnvelopeMode::from_name(&e.mode).unwrap();
        let mine = envelope_points(&pcm.samples, pcm.channels, pcm.rate, mode, e.window_ms, 0.0).unwrap();
        let mut ratios: Vec<f64> = e.points.iter().zip(&mine).filter(|(a, b)| a.y > 0.0 && b.y > 0.0).map(|(a, b)| a.y / b.y).collect();
        if ratios.is_empty() {
            c.add("levels: all below the threshold");
            let ok = mine.iter().all(|p| p.y < 2.0 * e.threshold);
            return if ok { levels.pass(&group) } else { levels.fail(&group, item.path, "stored all zero, measured not") };
        }
        ratios.sort_by(f64::total_cmp);
        let median = ratios[ratios.len() / 2];
        let err = ratios.iter().map(|r| (r - 1.0).abs()).sum::<f64>() / ratios.len() as f64;
        c.add(format!("median stored / measured {}", if (median - 1.0).abs() < 0.01 { "within 1% of 1".to_string() } else { format!("{median:.2}") }));
        // A level stored as zero (or not) against the measure only counts where the measured level is more than a
        // factor of two away from the threshold.
        let flips = e
            .points
            .iter()
            .zip(&mine)
            .filter(|(a, b)| (a.y > 0.0) != (b.y > e.threshold))
            .filter(|(_, b)| {
                let measured = b.y.max(1e-9);
                (measured / e.threshold).ln().abs() > std::f64::consts::LN_2
            })
            .count();
        c.add(format!(
            "mean level error {}",
            match err {
                x if x < 0.01 => "< 1%",
                x if x < 0.02 => "1-2%",
                x if x < 0.05 => "2-5%",
                _ => ">= 5%",
            }
        ));
        if worst.len() < 8 || err > worst[worst.len() - 1].0 {
            worst.push((err, format!("{} median ratio {median:.3}", item.path)));
            worst.sort_by(|a, b| b.0.total_cmp(&a.0));
            worst.truncate(8);
        }
        if err <= TOLERANCE && flips == 0 {
            levels.pass(&group);
        } else {
            levels.fail(&group, item.path, &format!("mean error {err:.3}, {flips} zero flips"));
        }
    });
    for r in [&layout, &shape, &decoded, &levels] {
        r.print();
    }
    c.print("census");
    println!("largest errors: {worst:#?}");
    println!("in {:.1?}", start.elapsed());
    layout.assert_all_pass();
    shape.assert_all_pass();
    decoded.assert_all_pass();
    // Build 27334807: 10 of 95,610 are further off (sources edited after compiling, or MP3 coding error).
    levels.assert_rate_at_least("", 0.9998);
}

/// Task 5: every event file rebuilt, a no-op edit of every event identical, every name hashed without a
/// collision, and `vsnd_duration` against the duration rule.
#[test]
#[ignore = "reads the installed game"]
fn sound_events_rebuild_and_hash() {
    use s2_sound::{EventIndex, SoundEvents};
    use std::collections::HashMap;
    let Some(corpus) = Corpus::open() else { return };
    let start = Instant::now();
    let (mut same, mut noop) = (Report::default(), Report::default());
    let mut c = Census::default();
    let mut index = EventIndex::new();
    let mut collisions = Vec::new();
    let mut names: std::collections::HashSet<String> = std::collections::HashSet::new();
    // Each event's sounds and stored duration.
    let mut named: Vec<(Vec<String>, f64)> = Vec::new();
    let filter = Filter { extensions: vec!["vsndevts_c".into()], ..Filter::default() };
    corpus.for_each(&filter, |item| {
        let e = match SoundEvents::parse(item.bytes) {
            Ok(e) => e,
            Err(err) => return same.fail("parse", item.path, &err.to_string()),
        };
        match e.to_bytes() {
            Ok(b) if b == item.bytes => same.pass("vsndevts_c"),
            Ok(_) => same.fail("vsndevts_c", item.path, "bytes differ"),
            Err(err) => same.fail("vsndevts_c", item.path, &err.to_string()),
        }
        collisions.extend(index.add(item.path, &e).into_iter().map(|x| format!("{} ({}) / {} ({})", x.name, x.file, x.other, x.other_file)));
        c.add(format!("auto duration flag {}", if e.auto_duration() { "on (set or absent)" } else { "off" }));
        if e.data().get(&"_auto_calc_vnsd_duration_".parse().unwrap()).is_some() {
            c.add("auto duration flag present in the file");
        }
        let mut edited = e.clone();
        for ev in e.events() {
            c.add("events");
            if !names.insert(ev.name.to_owned()) {
                c.add("name in more than one file");
            }
            let files: Vec<&str> = ev.vsnd_files();
            if let Some(d) = ev.vsnd_duration() {
                edited.set_vsnd_duration(ev.name, d).unwrap();
            }
            if !files.is_empty() {
                edited.set_vsnd_files(ev.name, &files).unwrap();
            }
            if let Some(d) = ev.vsnd_duration() {
                named.push((files.iter().map(|s| s.to_string()).collect(), d));
            }
        }
        match edited.to_bytes() {
            Ok(b) if b == item.bytes => noop.pass("vsndevts_c"),
            Ok(_) => noop.fail("vsndevts_c", item.path, "a no-op edit changed the bytes"),
            Err(err) => noop.fail("vsndevts_c", item.path, &err.to_string()),
        }
        if e.subassets().is_some_and(|s| s == e.events().map(|x| x.name).collect::<Vec<_>>()) {
            c.add("files: RED2 list = events in order");
        }
    });
    // The duration rule: the longest of the event's sounds.
    let mut durations: HashMap<String, Option<f64>> = HashMap::new();
    corpus.for_each(&sounds(1), |item| {
        let d = Sound::parse(item.bytes).ok().and_then(|s| s.info().ok()).map(|i| i.duration);
        durations.insert(item.path.to_owned(), d);
    });
    for (names, stored) in &named {
        let ds: Option<Vec<f64>> = names.iter().map(|f| durations.get(&format!("{}_c", f.trim_end_matches("_c"))).copied().flatten()).collect();
        let Some(ds) = ds.filter(|d| !d.is_empty()) else {
            c.add("duration: a named sound is missing");
            continue;
        };
        let rule = f64::from(ds.iter().cloned().fold(0.0, f64::max) as f32);
        c.add(match (rule - stored).abs() {
            0.0 => "duration: = longest sound",
            x if x < 0.0015 => "duration: within 1.5 ms of the longest sound (source at another rate)",
            _ => "duration: off by more (files changed since)",
        });
    }
    same.print();
    noop.print();
    c.print("census");
    println!("{} distinct names, {} hashes, collisions {collisions:?}, in {:.1?}", names.len(), index.len(), start.elapsed());
    same.assert_all_pass();
    noop.assert_all_pass();
    assert!(collisions.is_empty());
    assert_eq!(index.len(), names.len());
}
