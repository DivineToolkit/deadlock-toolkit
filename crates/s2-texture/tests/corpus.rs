//! Every texture of the installed game's two archives: parse, lay out, write back, read the sheet, decode.
//!
//! cargo test -p s2-texture --release --all-features --test corpus -- --ignored --nocapture

use std::collections::BTreeMap;
use std::time::Instant;

use s2_testkit::{Corpus, Filter, Item, Report};
use s2_texture::{Format, Texture};

/// Formats with no RGBA view: one or two channels of 16 or 32 bits.
const NOT_DECODED: &[Format] = &[Format::R16, Format::RG1616, Format::R16F, Format::R32F, Format::R32_UINT];

#[derive(Default)]
struct Gate {
    read: Report,
    same: Report,
    decoded: Report,
    skipped: BTreeMap<String, usize>,
    ycocg: usize,
    sheets: usize,
    too_many_mips: usize,
}

fn check(g: &mut Gate, item: &Item<'_>) {
    let t = match Texture::parse(item.bytes) {
        Ok(t) => t,
        Err(e) => return g.read.fail("?", item.path, &e.to_string()),
    };
    let name = t.header().format.to_string();
    // The game reads the pixels from the size field on; the crate from the end of the last block.
    let (field, start) = (t.resource().header().size as usize, item.bytes.len() - t.pixels().len());
    if field != start {
        return g.read.fail(&name, item.path, &format!("size field {field}, the pixels start at {start}"));
    }
    let layout = match t.layout() {
        Ok(l) if l.slack == 0 => l,
        Ok(l) => return g.read.fail(&name, item.path, &format!("{} bytes no mip uses", l.slack)),
        Err(e) => return g.read.fail(&name, item.path, &e.to_string()),
    };
    if let Some(Err(e)) = t.sheet() {
        return g.read.fail(&name, item.path, &e.to_string());
    }
    g.read.pass(&name);
    let h = t.header();
    g.too_many_mips += usize::from(u32::from(h.width.max(h.height).max(h.depth)) < 1 << h.mip_count.saturating_sub(1));
    g.sheets += usize::from(t.sheet().is_some());
    g.ycocg += usize::from(t.is_ycocg());
    let rebuilt = t.rebuild(t.data().to_vec(), t.pixels().to_vec()).ok();
    if rebuilt.as_deref() == Some(item.bytes) && t.unpacked().ok().as_deref() == Some(item.bytes) {
        g.same.pass(&name);
    } else {
        g.same.fail(&name, item.path, "bytes differ");
    }
    if NOT_DECODED.contains(&t.header().format) {
        *g.skipped.entry(name).or_default() += 1;
        return;
    }
    decode(g, &t, &layout, &name, item.path);
}

/// Every layer of mip 0 and the first layer of the smallest mip, each the size the layout gives.
#[cfg(feature = "decode")]
fn decode(g: &mut Gate, t: &Texture<'_>, layout: &s2_texture::Layout, name: &str, path: &str) {
    let mut targets: Vec<(u8, u32, u32, u32)> = Vec::new();
    match (layout.levels.first(), layout.levels.last()) {
        (Some(top), Some(last)) => {
            targets.extend((0..top.layers).map(|l| (0, l, u32::from(top.width), u32::from(top.height))));
            targets.push((last.mip, 0, u32::from(last.width), u32::from(last.height)));
        }
        _ => targets.push((0, 0, u32::from(t.header().width), u32::from(t.header().height))),
    }
    for (mip, layer, w, h) in targets {
        match t.decode(mip, layer) {
            Ok(img) if (img.width, img.height) == (w, h) => {}
            Ok(img) => return g.decoded.fail(name, path, &format!("mip {mip} is {}x{}, the header says {w}x{h}", img.width, img.height)),
            Err(e) => return g.decoded.fail(name, path, &format!("mip {mip} layer {layer}: {e}")),
        }
    }
    g.decoded.pass(name);
}

#[cfg(not(feature = "decode"))]
fn decode(_: &mut Gate, _: &Texture<'_>, _: &s2_texture::Layout, _: &str, _: &str) {}

#[test]
#[ignore = "reads the installed game"]
fn every_texture_reads_and_writes_back() {
    let Some(corpus) = Corpus::open() else { return };
    let mut g = Gate::default();
    let filter = Filter { extensions: vec!["vtex_c".into()], every_nth: 1, max_per_extension: None };
    let start = Instant::now();
    corpus.for_each(&filter, |item| check(&mut g, item));
    println!(
        "{} textures in {:.1} s; {} with a sprite sheet, {} YCoCg, {} with more mips than their size allows",
        g.read.passed() + g.read.failed(),
        start.elapsed().as_secs_f64(),
        g.sheets,
        g.ycocg,
        g.too_many_mips
    );
    println!("\n## parse, size field, layout, sheet\n");
    g.read.print();
    println!("\n## identical bytes after rebuild and unpack\n");
    g.same.print();
    if cfg!(feature = "decode") {
        println!("\n## decode\n");
        g.decoded.print();
        println!("not decoded: {:?}", g.skipped);
    }
    g.read.assert_all_pass();
    g.same.assert_all_pass();
    if cfg!(feature = "decode") {
        g.decoded.assert_all_pass();
    }
}
