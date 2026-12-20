//! Every sound and sound event file of the installed game.
//!
//! cargo test -p s2-sound --release --all-features --test corpus -- --ignored --nocapture --test-threads 1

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
