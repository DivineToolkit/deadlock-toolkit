//! Every buffer of every model of the installed game: decode, re-encode, rewrite and layouts.
//!
//! cargo test -p s2-model --features mesh --release --test buffers -- --ignored --nocapture

#![cfg(feature = "mesh")]
#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use s2_model::vbib::Vbib;
use s2_model::{decode_stored, encode_stored, meshopt, BufferAt, BufferInfo, Model, MAX_BUFFER_BYTES};
use s2_resource::FourCC;
use s2_testkit::{Corpus, Filter, Item, Report};

#[derive(Default)]
struct Gate {
    decode: Report,
    again: Report,
    rewrite: Report,
    vbib: Report,
    edit: Report,
    layouts: Report,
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
            s2_model::BufferList::Vertex => "vertex",
            s2_model::BufferList::Index => "index",
            s2_model::BufferList::Tools => "tools",
        },
        BufferAt::Vbib { index: false, .. } => "old vertex",
        BufferAt::Vbib { index: true, .. } => "old index",
        BufferAt::ToolsVbib { .. } => "old tools",
    }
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
        // Valve's bytes against this crate's encoder, for the streams it writes (vertex v0, index v1).
        if coded && b.codec.meshopt && !b.codec.zstd {
            let stored = stored_of(m, b);
            if b.codec.vertex && meshopt::vertex_version(&stored) == Some(0) {
                let same = meshopt::encode_vertices(&decoded, b.stride as usize).is_ok_and(|e| e == stored);
                g.count(format!("{k} v0 vertex stream re-encoded byte-identical {same}"));
            } else if b.codec.vertex {
                g.count(format!("{k} vertex stream version {:?}", meshopt::vertex_version(&stored)));
            } else {
                let same = meshopt::encode_indices(&decoded, b.stride as usize).is_ok_and(|e| e == stored);
                g.count(format!("{k} index stream version {:?} re-encoded byte-identical {same}", meshopt::index_version(&stored)));
            }
        }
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
        if first_changed.is_none() && !decoded.is_empty() {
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
            BufferAt::List { list: s2_model::BufferList::Vertex, .. } => "render",
            BufferAt::List { .. } => "tools",
            _ => "old",
        };
        g.distinct.entry(group).or_default().insert(format!("{} {}", l.stride, key.join(",")));
    }
}

fn stored_of(m: &Model<'_>, b: &BufferInfo) -> Vec<u8> {
    match b.at {
        BufferAt::List { .. } => m.block(b.block).unwrap().to_vec(),
        BufferAt::Vbib { index, buffer, .. } => {
            let v = Vbib::parse(m.block(b.block).unwrap()).unwrap();
            (if index { v.index } else { v.vertex }).swap_remove(buffer).data
        }
        BufferAt::ToolsVbib { buffer, .. } => Vbib::parse(m.block(b.block).unwrap()).unwrap().vertex.swap_remove(buffer).data,
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_buffer_decodes_and_rewrites() {
    let Some(corpus) = Corpus::open() else { return };
    let mut g = Gate::default();
    let filter = Filter { extensions: vec!["vmdl_c".into()], every_nth: 1, max_per_extension: None };
    let start = Instant::now();
    corpus.for_each(&filter, |item| {
        let m = Model::parse(item.bytes).unwrap();
        model(&mut g, item, &m);
    });
    println!("{:.1} s, largest decoded buffer {} bytes", start.elapsed().as_secs_f64(), g.largest);
    for (k, n) in &g.n {
        println!("{n:>8}  {k}");
    }
    for (k, s) in &g.distinct {
        println!("{:>8}  distinct {k} layouts", s.len());
    }
    for (name, r) in [
        ("decode at count * size", &g.decode),
        ("decode, encode, decode", &g.again),
        ("unchanged rewrite", &g.rewrite),
        ("changed buffer", &g.edit),
        ("old layout blocks", &g.vbib),
        ("layouts fit their stride", &g.layouts),
    ] {
        println!("\n## {name}\n");
        r.print();
    }
    for r in [&g.decode, &g.again, &g.rewrite, &g.edit, &g.vbib, &g.layouts] {
        r.assert_all_pass();
    }
}
