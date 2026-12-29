//! Every KV1 text file of the installed game, in its VPKs and on disk: parse, write back, edit one value.
//!
//! cargo test -p s2-kv1 --release --test corpus -- --ignored --nocapture

use std::collections::BTreeMap;
use std::time::Instant;

use s2_kv1::{Block, Document, Encoding, New, Options, Pair, Value};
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
        _ => "other",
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

/// The text of a file as UTF-8, whatever its encoding.
fn body(bytes: &[u8], encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Utf8Bom => bytes.get(3..).unwrap_or_default().to_vec(),
        Encoding::Utf16Le => {
            let units: Vec<u16> = bytes.get(2..).unwrap_or_default().as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            String::from_utf16_lossy(&units).into_bytes()
        }
        _ => bytes.to_vec(),
    }
}

/// `after` is `before` with the bytes `old` at some place replaced by `new`, and nothing else changed.
fn only_the_value_changed(before: &[u8], after: &[u8], old: &[u8], new: &[u8]) -> Result<(), String> {
    let common = |a: &[u8], b: &[u8]| a.iter().zip(b).take_while(|(x, y)| x == y).count();
    // The first byte that differs lies inside the old and the new value.
    let at = common(before, after).checked_sub(common(old, new)).ok_or("the value moved")?;
    let (head, tail) = (before.get(..at).ok_or("short")?, before.get(at + old.len()..).ok_or("short")?);
    let ok = before.get(at..at + old.len()) == Some(old)
        && after.get(..at) == Some(head)
        && after.get(at..at + new.len()) == Some(new)
        && after.get(at + new.len()..) == Some(tail);
    ok.then_some(()).ok_or_else(|| format!("bytes outside the value changed, around byte {at}"))
}

fn pair_ref<'a>(doc: &'a Document, path: &[usize]) -> Option<&'a Pair> {
    let (last, parents) = path.split_last()?;
    let mut block = doc.root();
    for &i in parents {
        block = block.pairs().get(i)?.block()?;
    }
    block.pairs().get(*last)
}

/// Sets one value to `new`: only that value may change, byte for byte.
fn edit_one(doc: &Document, options: Options, path: &[usize], new: &str) -> Result<(), String> {
    let mut edited = doc.clone();
    let pair = pair_at(&mut edited, path).ok_or("pair vanished")?;
    let old_raw = match pair.value() {
        Value::Text(t) => t.raw().to_vec(),
        Value::Block(_) => return Err("not text".into()),
    };
    pair.set_text(new).map_err(|e| format!("{new:?}: {e}"))?;
    let new_raw = match pair.value() {
        Value::Text(t) => t.raw().to_vec(),
        Value::Block(_) => return Err("became a block".into()),
    };
    let bytes = edited.to_bytes();
    let reread = Document::parse_with(&bytes, options).map_err(|e| format!("edited text does not parse: {e}"))?;
    let (mut want, mut got) = (Vec::new(), Vec::new());
    tokens(doc.root(), &mut want);
    tokens(reread.root(), &mut got);
    let changed: Vec<usize> = (0..want.len().max(got.len())).filter(|&i| want.get(i) != got.get(i)).collect();
    if want.len() != got.len() || changed.len() > 1 || (changed.len() == 1 && got[changed[0]] != new_raw) {
        return Err(format!("editing a value to {new:?} changed {} tokens", changed.len()));
    }
    if pair_ref(&reread, path).and_then(Pair::text).as_deref() != Some(new) {
        return Err(format!("{new:?} reads back as something else"));
    }
    only_the_value_changed(&body(&doc.to_bytes(), doc.encoding()), &body(&bytes, doc.encoding()), &old_raw, &new_raw)
}

/// Values to write: one that stays bare or quoted as it is, and one that needs quoting and escapes.
fn values(options: Options) -> [&'static str; 2] {
    ["edited", if options.escapes { "a \"q\" \\ b\n\tc" } else { "a b \\ c\td" }]
}

struct Gate {
    parsed: Report,
    same: Report,
    edited: Report,
    files: usize,
    pairs: usize,
    sources: BTreeMap<String, usize>,
    utf16: usize,
}

fn check(g: &mut Gate, source: &str, item: &Item<'_>) {
    g.files += 1;
    *g.sources.entry(source.to_owned()).or_default() += 1;
    let group = |e: Option<Encoding>| format!("{source}/{}/{}", item.extension, e.map_or("?", encoding_name));
    let options = Options::default().with_escapes(!NO_ESCAPES.contains(&item.path));
    let doc = match Document::parse_with(item.bytes, options) {
        Ok(d) => d,
        Err(e) => return g.parsed.fail(&group(None), item.path, &e.to_string()),
    };
    g.utf16 += usize::from(doc.encoding() == Encoding::Utf16Le);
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
    let result = picks.into_iter().flatten().try_for_each(|p| values(options).iter().try_for_each(|v| edit_one(&doc, options, p, v)));
    match result {
        Ok(()) => g.edited.pass(&name),
        Err(e) => g.edited.fail(&name, item.path, &e),
    }
}

/// What the corpus holds on each checked build: files (VPKs and disk together), UTF-16 files, text pairs.
struct Counts {
    build: u64,
    files: usize,
    utf16: usize,
    pairs: usize,
}

/// One row per build, added after checking the numbers by hand; `scripts/regions.txt` lost 136 pairs in the second.
/// The third has 29 more files, `citadel_christmas_items` in each language, with 12,400 pairs; the rest are new lines in older ones.
const KNOWN: &[Counts] = &[
    Counts { build: 27334807, files: 540, utf16: 2, pairs: 1_302_871 },
    Counts { build: 27545739, files: 540, utf16: 2, pairs: 1_302_735 },
    Counts { build: 27678042, files: 569, utf16: 2, pairs: 1_355_485 },
];

fn walk(corpus: &Corpus, mut each: impl FnMut(&str, &Item<'_>)) {
    let filter = Filter { extensions: EXTENSIONS.iter().map(|e| e.to_string()).collect(), every_nth: 1, max_per_extension: None };
    corpus.for_each(&filter, |item| {
        if !NOT_KV1_VPK.contains(&item.path) && !is_kv3(item.bytes) {
            each("vpk", item);
        }
    });
    corpus.for_each_loose(&filter, |item| {
        // Mods in the addons folder are not the game's files.
        if !NOT_KV1_DISK.contains(&item.path) && !item.path.starts_with("citadel/addons/") && !is_kv3(item.bytes) {
            each("disk", item);
        }
    });
}

#[test]
#[ignore = "reads the installed game"]
fn every_kv1_file_round_trips() {
    let Some(corpus) = Corpus::open() else { return };
    let mut g = Gate { parsed: Report::default(), same: Report::default(), edited: Report::default(), files: 0, pairs: 0, sources: BTreeMap::new(), utf16: 0 };
    let start = Instant::now();
    walk(&corpus, |source, item| check(&mut g, source, item));
    let secs = start.elapsed().as_secs_f64();
    println!("{} KV1 files, {} text pairs in {secs:.2} s ({:?}, {} UTF-16)", g.files, g.pairs, g.sources, g.utf16);
    println!("\n## parse\n");
    g.parsed.print();
    println!("\n## identical bytes after write\n");
    g.same.print();
    println!("\n## values edited, nothing else changed\n");
    g.edited.print();
    g.parsed.assert_all_pass();
    g.same.assert_all_pass();
    g.edited.assert_all_pass();
    for source in ["vpk", "disk"] {
        assert!(g.sources.get(source).is_some_and(|&n| n > 0), "no KV1 files from {source}: {:?}", g.sources);
    }
    // Every claim above holds on any build; the totals only on a build that was checked by hand.
    let build = corpus.install().build_id();
    let Some(known) = KNOWN.iter().find(|k| Some(k.build) == build) else {
        panic!(
            "build {build:?} is not in KNOWN: every file parsed and round-tripped, but verify the totals ({} files, {} UTF-16, {} pairs, {:?}) and add a row",
            g.files, g.utf16, g.pairs, g.sources
        );
    };
    assert_eq!((g.files, g.utf16, g.pairs), (known.files, known.utf16, known.pairs), "build {}: {:?}", known.build, g.sources);
}

/// Tree of keys, conditions and values, to compare an edited file with what the edit meant.
type Tree = Vec<(String, Option<String>, Node)>;

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Text(String),
    Block(Tree),
}

fn extract(b: &Block) -> Tree {
    b.iter()
        .map(|p| {
            let value = match p.value() {
                Value::Text(t) => Node::Text(t.text().into_owned()),
                Value::Block(b) => Node::Block(extract(b)),
            };
            (p.key().into_owned(), p.condition().map(|c| c.into_owned()), value)
        })
        .collect()
}

/// Index paths of every block, the top level first.
fn block_paths(b: &Block, at: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    out.push(at.clone());
    for (i, p) in b.iter().enumerate() {
        if let Some(c) = p.block() {
            at.push(i);
            block_paths(c, at, out);
            at.pop();
        }
    }
}

fn block_at<'a>(doc: &'a mut Document, path: &[usize]) -> &'a mut Block {
    let mut block = doc.root_mut();
    for &i in path {
        block = block.pairs_mut()[i].block_mut().unwrap_or_else(|| unreachable!("the path names blocks"));
    }
    block
}

fn tree_at<'a>(mut tree: &'a mut Tree, path: &[usize]) -> &'a mut Tree {
    for &i in path {
        tree = match &mut tree[i].2 {
            Node::Block(b) => b,
            Node::Text(_) => unreachable!("the path names blocks"),
        };
    }
    tree
}

/// Bytes before and after that differ once the common start and end are taken off.
fn changed(before: &[u8], after: &[u8]) -> (usize, usize) {
    let start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let room = before.len().min(after.len()) - start;
    let end = before.iter().rev().zip(after.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
    (before.len() - start - end, after.len() - start - end)
}

/// Sets, inserts and removes at the start, middle and end of three blocks; the edited file must read back as the edit meant.
fn edit_structure(doc: &Document, options: Options) -> Result<(), String> {
    let base = extract(doc.root());
    let original = doc.to_bytes();
    let mut blocks = Vec::new();
    block_paths(doc.root(), &mut Vec::new(), &mut blocks);
    let picks = [blocks.first(), blocks.get(blocks.len() / 2), blocks.last()];
    let value = values(options)[1];
    for path in picks.into_iter().flatten() {
        let n = tree_at(&mut base.clone(), path).len();
        let mut indexes = vec![0, n / 2, n];
        indexes.dedup();
        for i in indexes {
            for op in ["set", "insert", "remove"] {
                let (mut edited, mut model) = (doc.clone(), base.clone());
                let (block, pairs) = (block_at(&mut edited, path), tree_at(&mut model, path));
                match op {
                    "set" if i < n && matches!(pairs[i].2, Node::Text(_)) => {
                        block.pairs_mut()[i].set_text(value).map_err(|e| e.to_string())?;
                        pairs[i].2 = Node::Text(value.into());
                    }
                    "insert" => {
                        block.insert(i, "new key", New::Text(value)).map_err(|e| e.to_string())?;
                        pairs.insert(i, ("new key".into(), None, Node::Text(value.into())));
                    }
                    "remove" if i < n => {
                        block.remove(i);
                        pairs.remove(i);
                    }
                    _ => continue,
                }
                let after = edited.to_bytes();
                let again = Document::parse_with(&after, options).map_err(|e| format!("{op} {path:?}[{i}] does not parse: {e}"))?;
                if extract(again.root()) != model || again.to_bytes() != after {
                    return Err(format!("{op} {path:?}[{i}] reads back as another tree"));
                }
                if doc.encoding() != Encoding::Utf16Le {
                    let (gone, added) = changed(&original, &after);
                    if (op == "insert" && gone > 0) || (op == "remove" && added > 0) {
                        return Err(format!("{op} {path:?}[{i}] rewrote other bytes: {gone} gone, {added} added"));
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "reads the installed game"]
fn every_kv1_file_survives_inserts_and_removals() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    walk(&corpus, |source, item| {
        let options = Options::default().with_escapes(!NO_ESCAPES.contains(&item.path));
        let doc = Document::parse_with(item.bytes, options).unwrap_or_else(|e| panic!("{}: {e}", item.path));
        let name = format!("{source}/{}/{}", item.extension, encoding_name(doc.encoding()));
        match edit_structure(&doc, options) {
            Ok(()) => report.pass(&name),
            Err(e) => report.fail(&name, item.path, &e),
        }
    });
    report.print();
    report.assert_all_pass();
}
