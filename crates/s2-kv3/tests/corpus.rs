//! Every KV3 block of the installed game: decode, then encode back.
//!
//! cargo test -p s2-kv3 --release --test corpus -- --ignored --nocapture

use std::time::Instant;

use s2_kv3::patch::set_numbers;
use s2_kv3::{decode, payload, Compression, Document, Node, Number, Path, Val, Value};
use s2_testkit::{Corpus, Filter, Report};

/// Every resource type in the game archives except textures and sounds.
const EXTENSIONS: &[&str] = &[
    "vcd_c",
    "vcdlist_c",
    "vcss_c",
    "vdata_c",
    "vdsp_c",
    "vmat_c",
    "vmdl_c",
    "vmix_c",
    "vnmclip_c",
    "vnmgraph_c",
    "vnmskel_c",
    "vnmvar_c",
    "vpcf_c",
    "vpdi_c",
    "vpost_c",
    "vpulse_c",
    "vrman_c",
    "vrr_c",
    "vsmart_c",
    "vsnap_c",
    "vsndevts_c",
    "vsndstck_c",
    "vsurf_c",
    "vsvg_c",
    "vts_c",
    "vxml_c",
];

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The KV3 blocks of a resource file: header version 12, block table at 16.
fn kv3_blocks(file: &[u8]) -> Vec<(String, &[u8])> {
    let mut out = Vec::new();
    if u32_at(file, 4).map(|v| v & 0xFFFF) != Some(12) || u32_at(file, 8) != Some(8) {
        return out;
    }
    let count = u32_at(file, 12).unwrap_or(0) as usize;
    for i in 0..count.min(64) {
        let entry = 16 + 12 * i;
        let (Some(rel), Some(size)) = (u32_at(file, entry + 4), u32_at(file, entry + 8)) else { break };
        let start = entry + 4 + rel as usize;
        let Some(block) = file.get(start..start + size as usize) else { continue };
        if u32_at(block, 0).is_some_and(|m| m & 0xFFFF_FF00 == 0x4B56_3300 || m == 0x0356_4B56) {
            out.push((String::from_utf8_lossy(&file[entry..entry + 4]).into_owned(), block));
        }
    }
    out
}

fn group(ext: &str, kind: &str, block: &[u8], doc: Option<&Document>) -> String {
    let blobs = if block[0] >= 4 && u32_at(block, 56).unwrap_or(0) > 0 { "+blobs" } else { "" };
    let comp = match doc.map(|d| d.header.compression) {
        Some(Compression::None) => "none",
        Some(Compression::Lz4 { .. }) => "lz4",
        Some(Compression::Zstd) => "zstd",
        None => "?",
    };
    format!("{ext}/{kind}/v{}/{comp}{blobs}", block[0])
}

struct Gate {
    decoded: Report,
    payload: Report,
    bytes: Report,
    zstd: Report,
    blocks: usize,
}

fn run(filter: &Filter) -> Option<Gate> {
    let corpus = Corpus::open()?;
    let mut g = Gate { decoded: Report::default(), payload: Report::default(), bytes: Report::default(), zstd: Report::default(), blocks: 0 };
    let start = Instant::now();
    corpus.for_each(filter, |item| {
        for (kind, block) in kv3_blocks(item.bytes) {
            g.blocks += 1;
            let doc = match decode(block) {
                Ok(d) => d,
                Err(e) => {
                    g.decoded.fail(&group(item.extension, &kind, block, None), item.path, &e.to_string());
                    continue;
                }
            };
            let name = group(item.extension, &kind, block, Some(&doc));
            g.decoded.pass(&name);
            let out = match doc.encode() {
                Ok(o) => o,
                Err(e) => {
                    g.payload.fail(&name, item.path, &format!("encode: {e}"));
                    continue;
                }
            };
            match (payload(block), payload(&out)) {
                (Ok(a), Ok(b)) if a == b => g.payload.pass(&name),
                (Ok(a), Ok(b)) if a.counts != b.counts => g.payload.fail(&name, item.path, "header counts differ"),
                (Ok(_), Ok(_)) => g.payload.fail(&name, item.path, "decompressed bytes differ"),
                (a, b) => g.payload.fail(&name, item.path, &format!("{:?} {:?}", a.err(), b.err())),
            }
            let report = if doc.header.compression == Compression::Zstd { &mut g.zstd } else { &mut g.bytes };
            if out == block {
                report.pass(&name);
            } else {
                report.fail(&name, item.path, "bytes differ");
            }
        }
    });
    let secs = start.elapsed().as_secs_f64();
    println!("{} KV3 blocks in {secs:.1} s ({:.0} blocks/s)", g.blocks, g.blocks as f64 / secs);
    println!("\n## decode\n");
    g.decoded.print();
    println!("\n## decompressed payload and header counts after encode\n");
    g.payload.print();
    println!("\n## identical bytes, uncompressed and LZ4\n");
    g.bytes.print();
    println!("\n## identical bytes, ZSTD (counted apart)\n");
    g.zstd.print();
    Some(g)
}

fn filter(every_nth: usize, max_per_extension: Option<usize>) -> Filter {
    Filter { extensions: EXTENSIONS.iter().map(|e| e.to_string()).collect(), every_nth, max_per_extension }
}

#[test]
#[ignore = "reads the installed game"]
fn sampled_kv3_round_trip() {
    let Some(g) = run(&filter(10, Some(300))) else { return };
    g.decoded.assert_all_pass();
    g.payload.assert_all_pass();
    g.bytes.assert_all_pass();
}

#[test]
#[ignore = "reads the installed game; every KV3 block, several minutes"]
fn every_kv3_block_round_trips() {
    let Some(g) = run(&filter(1, None)) else { return };
    g.decoded.assert_all_pass();
    g.payload.assert_all_pass();
    g.bytes.assert_all_pass();
    // Valve's ZSTD output depends on its build machine and libzstd version; see the vault note.
    g.zstd.assert_rate_at_least("", 0.79);
}

/// The first numeric member of an object tree, as a path and its current value.
fn first_number(node: &Node, at: &Path, depth: usize) -> Option<(Path, Number)> {
    if depth > 8 {
        return None;
    }
    match &node.value {
        Val::Object(members) => members.iter().find_map(|(k, n)| first_number(n, &at.clone().key(k.as_str()), depth + 1)),
        Val::Array(items) => items.iter().enumerate().find_map(|(i, n)| first_number(n, &at.clone().index(i), depth + 1)),
        _ => match node.to_value() {
            Value::Int(i) => Some((at.clone(), Number::Int(i))),
            Value::UInt(u) => Some((at.clone(), Number::UInt(u))),
            Value::Double(d) if d.is_finite() => Some((at.clone(), Number::Double(d))),
            _ => None,
        },
    }
}

/// Setting a number to itself must hand back the very same block; a real change must decode as asked.
#[test]
#[ignore = "reads the installed game"]
fn patching_a_number_to_itself_keeps_the_block() {
    let Some(corpus) = Corpus::open() else { return };
    let (mut same, mut changed, mut none_or_lz4, mut zstd) = (Report::default(), Report::default(), 0, 0);
    corpus.for_each(&filter(10, Some(300)), |item| {
        for (kind, block) in kv3_blocks(item.bytes) {
            let Ok(doc) = decode(block) else { continue };
            let Some((path, n)) = first_number(&doc.root, &Path::root(), 0) else { continue };
            let name = group(item.extension, &kind, block, Some(&doc));
            match set_numbers(block, &[(path.clone(), n)]) {
                Ok(out) if out.skipped.is_empty() && out.bytes == block => same.pass(&name),
                Ok(_) => same.fail(&name, item.path, "bytes differ"),
                Err(e) => same.fail(&name, item.path, &e.to_string()),
            }
            if doc.header.compression == Compression::Zstd {
                zstd += 1;
            } else {
                none_or_lz4 += 1;
            }
            // A different value: the patched block decodes to the same document with only that number edited.
            let other = match n {
                Number::Int(i) => Number::Int(i.saturating_add(3)),
                Number::UInt(u) => Number::UInt(u.saturating_add(3)),
                Number::Double(d) => Number::Double(d + 0.5),
            };
            let mut want = doc.clone();
            let applied = want.set_number(&path, other).is_ok();
            match set_numbers(block, &[(path.clone(), other)]).map(|o| (o.skipped.is_empty(), decode(&o.bytes))) {
                Ok((true, Ok(got))) if applied && got == want => changed.pass(&name),
                Ok((false, Ok(got))) if !applied && got == doc => changed.pass(&name),
                other => changed.fail(&name, item.path, &format!("{:?}", other.map(|(s, d)| (s, d.is_ok())))),
            }
        }
    });
    println!("self-patch checked {none_or_lz4} uncompressed or LZ4 blocks and {zstd} ZSTD blocks");
    same.print();
    changed.print();
    same.assert_all_pass();
    changed.assert_all_pass();
}

/// A document shaped after itself from its plain view comes back equal.
#[test]
#[ignore = "reads the installed game"]
fn the_plain_view_shaped_after_its_document_is_the_document() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    corpus.for_each(&filter(10, Some(300)), |item| {
        for (kind, block) in kv3_blocks(item.bytes) {
            let Ok(doc) = decode(block) else { continue };
            let name = group(item.extension, &kind, block, Some(&doc));
            match Document::from_value_like(&doc.to_value(), &doc) {
                Ok(back) if back == doc => report.pass(&name),
                Ok(_) => report.fail(&name, item.path, "documents differ"),
                Err(e) => report.fail(&name, item.path, &e.to_string()),
            }
        }
    });
    report.print();
    report.assert_all_pass();
}

/// No game block holds an empty typed array, so mending leaves every one alone.
#[test]
#[ignore = "reads the installed game; every KV3 block"]
fn mended_leaves_every_game_block_alone() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    corpus.for_each(&filter(1, None), |item| {
        for (kind, block) in kv3_blocks(item.bytes) {
            let name = format!("{}/{kind}", item.extension);
            match s2_kv3::mended(block) {
                Ok(None) => report.pass(&name),
                Ok(Some(_)) => report.fail(&name, item.path, "a game block was mended"),
                Err(e) => report.fail(&name, item.path, &e.to_string()),
            }
        }
    });
    report.print();
    report.assert_all_pass();
}
