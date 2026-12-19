//! Every KV1 text file of the installed game, in its VPKs and on disk: parse, write back, edit one value.
//!
//! cargo test -p s2-kv1 --release --test corpus -- --ignored --nocapture

use std::time::Instant;

use s2_kv1::{Block, Document, Encoding, Options, Pair, Value};
use s2_testkit::{Corpus, Filter, Item, Report};

/// Extensions that hold KV1 text in this game.
const EXTENSIONS: &[&str] = &["gameevents", "gi", "lst", "res", "txt", "vcfg", "vdf"];

/// Files under those extensions in other formats.
const NOT_KV1_VPK: &[&str] = &["scripts/dsp_presets.txt", "stringtokendatabase.txt"];
const NOT_KV1_DISK: &[&str] = &[
    "bin/win64/steam_appid.txt",
    // UTF-16 with a 0x0D byte put before every 0x0A byte: no reader can decode it.
    "citadel/resource/steam_rich_presence.txt",
    "thirdpartylegalnotices.txt",
];

/// Files whose quoted paths end in a backslash, read without escapes.
const NO_ESCAPES: &[&str] = &["source1import_txtmap.txt"];

fn is_kv3(bytes: &[u8]) -> bool {
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    body.trim_ascii_start().starts_with(b"<!-- kv3")
}

fn encoding_name(e: Encoding) -> &'static str {
    match e {
        Encoding::Utf8 => "utf8",
        Encoding::Utf8Bom => "utf8-bom",
        Encoding::Utf16Le => "utf16le",
    }
}

/// Keys, values and conditions in file order, without the whitespace and comments.
fn tokens(block: &Block, out: &mut Vec<Vec<u8>>) {
    for p in block {
        out.push(p.key_token().raw().to_vec());
        if let Some(c) = p.condition() {
            out.push(c.as_bytes().to_vec());
        }
        match p.value() {
            Value::Text(t) => out.push(t.raw().to_vec()),
            Value::Block(b) => {
                out.push(b"{".to_vec());
                tokens(b, out);
                out.push(b"}".to_vec());
            }
        }
    }
}

/// Index paths of every text pair.
fn text_pairs(block: &Block, at: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    for (i, p) in block.iter().enumerate() {
        at.push(i);
        match p.block() {
            Some(b) => text_pairs(b, at, out),
            None => out.push(at.clone()),
        }
        at.pop();
    }
}

fn pair_at<'a>(doc: &'a mut Document, path: &[usize]) -> Option<&'a mut Pair> {
    let (last, parents) = path.split_last()?;
    let mut block = doc.root_mut();
    for &i in parents {
        block = block.pairs_mut().get_mut(i)?.block_mut()?;
    }
    block.pairs_mut().get_mut(*last)
}

/// Sets one value to `edited`: only that token may change.
fn edit_one(doc: &Document, options: Options, path: &[usize]) -> Result<(), String> {
    let mut edited = doc.clone();
    let pair = pair_at(&mut edited, path).ok_or("pair vanished")?;
    let old = pair.text().map(|t| t.into_owned()).ok_or("not text")?;
    pair.set_text("edited").map_err(|e| e.to_string())?;
    let new_raw = match pair.value() {
        Value::Text(t) => t.raw().to_vec(),
        Value::Block(_) => return Err("became a block".into()),
    };
    let reread = Document::parse_with(&edited.to_bytes(), options).map_err(|e| format!("edited text does not parse: {e}"))?;
    let (mut want, mut got) = (Vec::new(), Vec::new());
    tokens(doc.root(), &mut want);
    tokens(reread.root(), &mut got);
    let changed: Vec<usize> = (0..want.len().max(got.len())).filter(|&i| want.get(i) != got.get(i)).collect();
    if want.len() != got.len() || changed.len() != 1 || got[changed[0]] != new_raw {
        return Err(format!("editing {old:?} changed {} tokens", changed.len()));
    }
    if doc.encoding() != Encoding::Utf16Le {
        let delta = edited.to_bytes().len() as i64 - doc.to_bytes().len() as i64;
        if delta != new_raw.len() as i64 - want[changed[0]].len() as i64 {
            return Err("bytes outside the value changed".into());
        }
    }
    Ok(())
}

struct Gate {
    parsed: Report,
    same: Report,
    edited: Report,
    files: usize,
    pairs: usize,
}

fn check(g: &mut Gate, source: &str, item: &Item<'_>) {
    g.files += 1;
    let group = |e: Option<Encoding>| format!("{source}/{}/{}", item.extension, e.map_or("?", encoding_name));
    let options = Options { escapes: !NO_ESCAPES.contains(&item.path), ..Options::default() };
    let doc = match Document::parse_with(item.bytes, options) {
        Ok(d) => d,
        Err(e) => return g.parsed.fail(&group(None), item.path, &e.to_string()),
    };
    let name = group(Some(doc.encoding()));
    g.parsed.pass(&name);
    if doc.to_bytes() == item.bytes {
        g.same.pass(&name);
    } else {
        g.same.fail(&name, item.path, "bytes differ");
    }
    let mut paths = Vec::new();
    text_pairs(doc.root(), &mut Vec::new(), &mut paths);
    g.pairs += paths.len();
    let picks = [paths.first(), paths.get(paths.len() / 2), paths.last()];
    let result = picks.into_iter().flatten().try_for_each(|p| edit_one(&doc, options, p));
    match result {
        Ok(()) => g.edited.pass(&name),
        Err(e) => g.edited.fail(&name, item.path, &e),
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_kv1_file_round_trips() {
    let Some(corpus) = Corpus::open() else { return };
    let mut g = Gate { parsed: Report::default(), same: Report::default(), edited: Report::default(), files: 0, pairs: 0 };
    let filter = Filter { extensions: EXTENSIONS.iter().map(|e| e.to_string()).collect(), every_nth: 1, max_per_extension: None };
    let start = Instant::now();
    corpus.for_each(&filter, |item| {
        if !NOT_KV1_VPK.contains(&item.path) && !is_kv3(item.bytes) {
            check(&mut g, "vpk", item);
        }
    });
    corpus.for_each_loose(&filter, |item| {
        // Mods in the addons folder are not the game's files.
        if !NOT_KV1_DISK.contains(&item.path) && !item.path.starts_with("citadel/addons/") && !is_kv3(item.bytes) {
            check(&mut g, "disk", item);
        }
    });
    let secs = start.elapsed().as_secs_f64();
    println!("{} KV1 files, {} text pairs in {secs:.2} s", g.files, g.pairs);
    println!("\n## parse\n");
    g.parsed.print();
    println!("\n## identical bytes after write\n");
    g.same.print();
    println!("\n## one value edited, nothing else changed\n");
    g.edited.print();
    g.parsed.assert_all_pass();
    g.same.assert_all_pass();
    g.edited.assert_all_pass();
}
