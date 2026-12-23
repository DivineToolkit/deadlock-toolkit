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

#[derive(Debug, Default, PartialEq)]
struct Sheets {
    sheets: usize,
    sequences: usize,
    images: usize,
    clamped: usize,
    single_frame: usize,
    uneven: usize,
    /// Clamped sequences whose last frame lasts no time: the picture the pass ends on.
    timeless_ends: usize,
    cropped: usize,
    /// Images whose uncropped rect reaches slightly outside the texture.
    outside: usize,
    /// Images cropped to nothing.
    blank: usize,
    /// Frames no slot shows.
    unseen: usize,
    /// Slots with a rect that wrapped round the 16-bit store.
    wrapped: usize,
}

/// What the engine relies on when it bakes a sheet.
fn sheet_faults(sheet: &s2_texture::Sheet, n: &mut Sheets) -> Vec<String> {
    let mut faults = Vec::new();
    if sheet.version != 8 {
        faults.push(format!("version {}", sheet.version));
    }
    n.sheets += 1;
    for (index, s) in sheet.sequences.iter().enumerate() {
        let mut fault = |what: &str| faults.push(format!("sequence {index}: {what}"));
        n.sequences += 1;
        n.clamped += usize::from(s.clamps());
        n.single_frame += usize::from(s.frames.len() == 1);
        n.uneven += usize::from(s.frames.iter().any(|f| f.display_time != s.frames[0].display_time));
        if s.id as usize != index {
            fault("id is not the index");
        }
        for (at, f) in s.frames.iter().enumerate() {
            if f.display_time == 0.0 && s.clamps() && at > 0 && at + 1 == s.frames.len() {
                n.timeless_ends += 1;
            } else if !(f.display_time > 0.0 && f.display_time.is_finite()) {
                fault("a display time is not positive");
            }
        }
        let sum: f32 = s.frames.iter().map(|f| f.display_time).sum();
        if !(s.total_time > 0.0 && s.total_time == sum) {
            fault("the total time is not the sum of the display times");
        }
        let inside = |r: [f32; 4]| r.iter().all(|v| (0.0..=1.0).contains(v));
        for image in s.frames.iter().flat_map(|f| &f.images) {
            let (c, u) = (image.cropped, image.uncropped);
            n.images += 1;
            n.cropped += usize::from(c != u);
            n.outside += usize::from(!inside(u));
            n.blank += usize::from(c[0] == c[2] || c[1] == c[3]);
            if !inside(c) || !u.iter().all(|v| (-0.05..=1.05).contains(v)) || !(u[0] < u[2] && u[1] < u[3] && c[0] <= c[2] && c[1] <= c[3]) {
                fault("a rect is inverted or outside the texture");
            }
        }
        let Some(slots) = s.bake() else {
            fault("no frames, or a frame without an image");
            continue;
        };
        let mut seen = vec![false; s.frames.len()];
        for slot in 0..s2_texture::SHEET_SLOTS {
            let at = slots.sample(slot as f32 / s2_texture::SHEET_SLOTS as f32);
            seen[at.first] = true;
            seen[at.second] = true;
            let upright = |r: [f32; 4]| r[0] <= r[2] && r[1] <= r[3];
            if !(0.0..=1.0).contains(&at.blend) {
                fault("a slot's blend is outside 0..1");
            }
            n.wrapped += usize::from(!upright(at.crop) || !upright(at.first_rect) || !upright(at.second_rect));
        }
        n.unseen += seen.iter().filter(|s| !**s).count();
    }
    faults
}

#[test]
#[ignore = "reads the installed game"]
fn every_sheet_bakes_into_slots() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    let mut tallies: BTreeMap<String, Sheets> = BTreeMap::new();
    let filter = Filter { extensions: vec!["vtex_c".into()], every_nth: 1, max_per_extension: None };
    corpus.for_each(&filter, |item| {
        let Some(sheet) = Texture::parse(item.bytes).ok().and_then(|t| t.sheet()) else { return };
        let game = item.archive.parent().and_then(|p| p.file_name()).map_or_else(String::new, |f| f.to_string_lossy().into_owned());
        let n = tallies.entry(game).or_default();
        match sheet {
            Ok(sheet) => match sheet_faults(&sheet, n).first() {
                None => report.pass("sheet"),
                Some(f) => report.fail("sheet", item.path, f),
            },
            Err(e) => report.fail("sheet", item.path, &e.to_string()),
        }
    });
    println!("{tallies:#?}");
    report.print();
    report.assert_all_pass();
    let pinned = |v: [usize; 11]| {
        let [sheets, sequences, images, clamped, single_frame, uneven, timeless_ends, cropped, outside, blank, unseen] = v;
        Sheets { sheets, sequences, images, clamped, single_frame, uneven, timeless_ends, cropped, outside, blank, unseen, wrapped: 0 }
    };
    let want = [
        ("citadel".to_owned(), pinned([175, 1378, 13217, 979, 1073, 107, 97, 10525, 0, 187, 0])),
        ("core".to_owned(), pinned([42, 423, 1415, 344, 326, 35, 34, 827, 17, 2, 0])),
    ];
    assert_eq!(tallies.into_iter().collect::<Vec<_>>(), want);
}

/// Closeness of a rewritten texture to the game's own, per class.
#[cfg(feature = "encode")]
#[derive(Default)]
struct Closeness {
    n: usize,
    mean_abs: f64,
    worst: u8,
    mip1_psnr: (f64, usize),
    thumb_rgb: (f64, usize),
    thumb_a: (f64, usize),
    thumb_blocks: (usize, usize),
    refl: f64,
    refl_exact: usize,
    mips_same: (usize, usize),
}

#[cfg(feature = "encode")]
fn psnr(a: &[u8], b: &[u8], channels: std::ops::Range<usize>) -> f64 {
    let (mut se, mut n) = (0f64, 0f64);
    for (x, y) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        for c in channels.clone() {
            se += (f64::from(x[c]) - f64::from(y[c])).powi(2);
            n += 1.0;
        }
    }
    if se == 0.0 {
        99.0
    } else {
        10.0 * (255.0f64.powi(2) * n / se).log10()
    }
}

#[cfg(feature = "encode")]
fn rgba(img: s2_texture::Image) -> Option<Vec<u8>> {
    match img.pixels {
        s2_texture::Pixels::Rgba8(p) => Some(p),
        _ => None,
    }
}

#[cfg(feature = "encode")]
fn thumbnail(t: &Texture<'_>) -> Option<Vec<u8>> {
    let bytes = t.extra(s2_texture::ExtraKind::FALLBACK_BITS)?;
    let bytes = bytes.get(bytes.len().checked_sub(1024)?..)?;
    let mut out = vec![0u8; 32 * 32 * 4];
    for (i, b) in bytes.as_chunks::<16>().0.iter().enumerate() {
        bcdec_rs::bc3(b, &mut out[(i / 8 * 4 * 32 + i % 8 * 4) * 4..], 32 * 4);
    }
    Some(out)
}

/// Every `NTH`-th texture (default 10) the crate can write: decoded, replaced with its own picture, read again.
#[cfg(feature = "encode")]
#[test]
#[ignore = "reads the installed game"]
fn replaced_textures_stay_close_to_the_game() {
    let Some(corpus) = Corpus::open() else { return };
    let nth = std::env::var("NTH").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    let filter = Filter { extensions: vec!["vtex_c".into()], every_nth: nth, max_per_extension: None };
    let writable = [Format::RGBA8888, Format::BGRA8888, Format::DXT1, Format::DXT5, Format::ATI1N, Format::ATI2N, Format::BC7];
    let mut report = Report::default();
    let mut classes: BTreeMap<String, Closeness> = BTreeMap::new();
    let start = Instant::now();
    corpus.for_each(&filter, |item| {
        let Ok(t) = Texture::parse(item.bytes) else { return };
        let h = t.header().clone();
        if !writable.contains(&h.format) || h.flags.contains(s2_texture::Flags::VOLUME) {
            return;
        }
        let mut class = h.format.to_string();
        if t.is_ycocg() && h.format == Format::DXT5 {
            class += " ycocg";
        }
        class += if h.mip_count > 1 { " mips" } else { " one mip" };
        let Some(before) = t.decode(0, 0).ok().and_then(rgba) else { return report.fail(&class, item.path, "decode before") };
        let image = s2_texture::Image::rgba8(u32::from(h.width), u32::from(h.height), before.clone()).unwrap();
        let out = match t.replace(0, &image) {
            Ok(o) => o,
            Err(e) => return report.fail(&class, item.path, &format!("replace: {e}")),
        };
        let Ok(back) = Texture::parse(&out) else { return report.fail(&class, item.path, "parse after") };
        match back.layout() {
            Ok(l) if l.slack == 0 && back.pixels().len() == t.pixels().len() => {}
            _ => return report.fail(&class, item.path, "layout after"),
        }
        let Some(after) = back.decode(0, 0).ok().and_then(rgba) else { return report.fail(&class, item.path, "decode after") };
        report.pass(&class);
        let c = classes.entry(class).or_default();
        c.n += 1;
        let diffs = before.iter().zip(&after).map(|(a, b)| a.abs_diff(*b));
        c.mean_abs += diffs.clone().map(f64::from).sum::<f64>() / before.len() as f64;
        c.worst = c.worst.max(diffs.max().unwrap_or(0));
        if h.mip_count > 1 {
            if let (Some(a), Some(b)) = (t.decode(1, 0).ok().and_then(rgba), back.decode(1, 0).ok().and_then(rgba)) {
                c.mip1_psnr.0 += psnr(&a, &b, 0..4);
                c.mip1_psnr.1 += 1;
            }
        }
        if h.mip_count > 1 && matches!(h.format, Format::RGBA8888 | Format::BGRA8888) {
            for m in 1..h.mip_count {
                if let (Ok(a), Ok(b)) = (t.layer(m, 0), back.layer(m, 0)) {
                    c.mips_same.0 += a.iter().zip(b.iter()).filter(|(x, y)| x == y).count();
                    c.mips_same.1 += a.len();
                }
            }
        }
        if let (Some(a), Some(b)) = (t.extra(s2_texture::ExtraKind::FALLBACK_BITS), back.extra(s2_texture::ExtraKind::FALLBACK_BITS)) {
            if a.len() >= 1024 && b.len() >= 1024 {
                let (a, b) = (&a[a.len() - 1024..], &b[b.len() - 1024..]);
                c.thumb_blocks.0 += a.chunks(16).zip(b.chunks(16)).filter(|(x, y)| x == y).count();
                c.thumb_blocks.1 += 64;
            }
        }
        if let (Some(a), Some(b)) = (thumbnail(&t), thumbnail(&back)) {
            c.thumb_rgb.0 += psnr(&a, &b, 0..3);
            c.thumb_rgb.1 += 1;
            c.thumb_a.0 += psnr(&a, &b, 3..4);
            c.thumb_a.1 += 1;
        }
        let (r0, r1) = (h.reflectivity, back.header().reflectivity);
        c.refl += (0..4).map(|i| f64::from((r0[i] - r1[i]).abs())).fold(0.0, f64::max);
        c.refl_exact += usize::from((0..4).all(|i| r0[i].to_bits() == r1[i].to_bits()));
    });
    println!("{} textures in {:.1} s\n", report.passed() + report.failed(), start.elapsed().as_secs_f64());
    report.print();
    println!(
        "{:<22} {:>5} {:>9} {:>6} {:>13} {:>14} {:>12} {:>12} {:>10} {:>11} {:>11}",
        "class", "n", "mean |d|", "worst", "mip 1 PSNR", "thumb RGB PSNR", "thumb A PSNR", "thumb same", "refl |d|", "refl exact", "mips same"
    );
    let pct = |(a, n): (usize, usize)| if n == 0 { "-".to_string() } else { format!("{:.1}%", 100.0 * a as f64 / n as f64) };
    let avg = |(s, n): (f64, usize)| if n == 0 { "-".to_string() } else { format!("{:.1} ({n})", s / n as f64) };
    for (k, c) in &classes {
        let n = c.n as f64;
        println!(
            "{k:<22} {:>5} {:>9.3} {:>6} {:>13} {:>14} {:>12} {:>12} {:>10.4} {:>11} {:>11}",
            c.n,
            c.mean_abs / n,
            c.worst,
            avg(c.mip1_psnr),
            avg(c.thumb_rgb),
            avg(c.thumb_a),
            pct(c.thumb_blocks),
            c.refl / n,
            pct((c.refl_exact, c.n)),
            pct(c.mips_same)
        );
    }
    report.assert_all_pass();
    // Plain 8-bit mips are the compiler's to the byte but where the source held colour the file does not keep.
    if let Some(c) = classes.get("BGRA8888 mips").filter(|c| c.mips_same.1 > 0) {
        assert!(c.mips_same.0 as f64 >= 0.99 * c.mips_same.1 as f64, "BGRA8888 mips same {} of {}", c.mips_same.0, c.mips_same.1);
    }
}

/// The special dependencies of a texture's edit info, each entry with the wire types of its values.
#[cfg(feature = "encode")]
fn specials(t: &Texture<'_>) -> Option<Vec<String>> {
    let doc = s2_kv3::decode(t.resource().find(s2_resource::FourCC::RED2)?.1).ok()?;
    let s2_kv3::Val::Object(members) = doc.root.value else { return None };
    let (_, deps) = members.into_iter().find(|(k, _)| k == "m_SpecialDependencies")?;
    match deps.value {
        s2_kv3::Val::Typed(t) => Some(t.items.iter().map(|v| format!("{v:?}")).collect()),
        s2_kv3::Val::Array(list) => Some(list.iter().map(|n| format!("{:?}", n.value)).collect()),
        _ => None,
    }
}

/// Every game 2D ATI1N texture whose edit info names the box mip filter, rebuilt by `ati1n_texture` from its own
/// mip 0 (cut to its kind-3 size when that is smaller): the header, extra data, chain and edit info entries must
/// be the game's whenever the game's chain is whole; the mean colour, thumbnail and mips are measured.
#[cfg(feature = "encode")]
#[test]
#[ignore = "reads the installed game"]
fn new_ati1n_textures_are_laid_out_as_the_games() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vtex_c".into()], every_nth: 1, max_per_extension: None };
    let mut report = Report::default();
    let (mut n, mut refl, mut refl_exact, mut thumb_same, mut top_abs, mut mips_abs, mut specials_same) =
        (0usize, 0f64, 0usize, 0usize, 0f64, (0f64, 0f64), 0usize);
    let (mut thumb_px_same, mut thumb_psnr) = (0usize, 0f64);
    corpus.for_each(&filter, |item| {
        let Ok(t) = Texture::parse(item.bytes) else { return };
        let h = t.header().clone();
        if h.format != Format::ATI1N || h.depth != 1 || h.mip_count == 0 {
            return;
        }
        let named = specials(&t).is_some_and(|l| l.iter().any(|d| d.contains("\"Texture Compiler Version Mip Box\"")));
        if !named {
            return;
        }
        let fill = t.extra(s2_texture::ExtraKind::FILL_TO_POWER_OF_TWO).map(|p| (u16::from_le_bytes([p[2], p[3]]), u16::from_le_bytes([p[4], p[5]])));
        let (w, hh) = match fill {
            Some((fw, fh)) if fw > h.width || fh > h.height => return report.pass("skipped: made from a larger source"),
            Some((fw, fh)) if fw > 0 && fh > 0 => (fw, fh),
            _ => (h.width, h.height),
        };
        let Some(full) = t.decode(0, 0).ok().and_then(rgba) else { return report.fail("decode", item.path, "decode") };
        let cut: Vec<u8> = (0..usize::from(hh)).flat_map(|y| full[y * usize::from(h.width) * 4..][..usize::from(w) * 4].to_vec()).collect();
        let Ok(img) = s2_texture::Image::rgba8(u32::from(w), u32::from(hh), cut) else { return report.fail("image", item.path, "image") };
        let Ok(out) = s2_texture::ati1n_texture(&img) else { return report.fail("build", item.path, "build") };
        let Ok(back) = Texture::parse(&out) else { return report.fail("build", item.path, "parse") };
        let b = back.header();
        let kinds = |h: &s2_texture::Header| h.extra.iter().map(|e| (e.kind, e.size)).collect::<Vec<_>>();
        let same = (b.version, b.width, b.height, b.depth, b.flags, b.mip_count, b.picmip0)
            == (h.version, h.width, h.height, h.depth, h.flags, h.mip_count, h.picmip0)
            && kinds(b) == kinds(&h)
            && back.extra(s2_texture::ExtraKind::FILL_TO_POWER_OF_TWO) == t.extra(s2_texture::ExtraKind::FILL_TO_POWER_OF_TWO)
            && b.reflectivity[1..] == h.reflectivity[1..]
            && back.pixels().len() == t.pixels().len()
            && back.layout().is_ok_and(|l| l.slack == 0);
        if same {
            report.pass("layout as the game's");
        } else if b.mip_count > h.mip_count {
            return report.pass("chain cut short by the game (a setting the file does not keep)");
        } else {
            return report.fail(
                "layout",
                item.path,
                &format!("{:?} vs {:?}", (b.width, b.height, b.mip_count, kinds(b)), (h.width, h.height, h.mip_count, kinds(&h))),
            );
        }
        n += 1;
        refl += f64::from((b.reflectivity[0] - h.reflectivity[0]).abs());
        refl_exact += usize::from(b.reflectivity[0].to_bits() == h.reflectivity[0].to_bits());
        specials_same += usize::from(specials(&back) == specials(&t));
        if let (Some(x), Some(y)) = (t.extra(s2_texture::ExtraKind::FALLBACK_BITS), back.extra(s2_texture::ExtraKind::FALLBACK_BITS)) {
            thumb_same += x.chunks(16).zip(y.chunks(16)).filter(|(p, q)| p == q).count();
        }
        if let (Some(x), Some(y)) = (thumbnail(&t), thumbnail(&back)) {
            thumb_px_same += usize::from(x == y);
            thumb_psnr += psnr(&x, &y, 0..4);
        }
        if let Some(a) = back.decode(0, 0).ok().and_then(rgba) {
            top_abs += a.iter().zip(&full).step_by(4).map(|(p, q)| f64::from(p.abs_diff(*q))).sum::<f64>() / (a.len() / 4) as f64;
        }
        for m in 1..h.mip_count {
            if let (Some(a), Some(g)) = (back.decode(m, 0).ok().and_then(rgba), t.decode(m, 0).ok().and_then(rgba)) {
                mips_abs.0 += a.iter().zip(&g).step_by(4).map(|(p, q)| f64::from(p.abs_diff(*q))).sum::<f64>();
                mips_abs.1 += (a.len() / 4) as f64;
            }
        }
    });
    report.print();
    let k = n.max(1) as f64;
    println!(
        "{n} with the game's layout: edit info entries identical {specials_same}; red mean colour exact {refl_exact}, mean |d| {:.6}; thumbnail blocks identical {:.1}%, decoded identical {thumb_px_same}, PSNR {:.1}; mip 0 mean |d| {:.3}; mips 1+ mean |d| {:.3}",
        refl / k,
        100.0 * thumb_same as f64 / (64 * n.max(1)) as f64,
        thumb_psnr / k,
        top_abs / k,
        mips_abs.0 / mips_abs.1.max(1.0)
    );
    report.assert_all_pass();
}

/// Distance of rebuilt mips from the game's, summed over mips 1 and on.
#[cfg(feature = "encode")]
#[derive(Default)]
struct MipDistance {
    n: usize,
    /// RGB over every texel, RGB over texels the game's mip shows (alpha above 0), alpha; each (sum of |d|, count).
    rgb: (f64, f64),
    shown: (f64, f64),
    alpha: (f64, f64),
}

#[cfg(feature = "encode")]
impl MipDistance {
    fn add(&mut self, game: &[u8], ours: &[u8]) {
        for (g, o) in game.as_chunks::<4>().0.iter().zip(ours.as_chunks::<4>().0) {
            let d: f64 = (0..3).map(|c| f64::from(g[c].abs_diff(o[c]))).sum();
            self.rgb.0 += d;
            self.rgb.1 += 3.0;
            if g[3] > 0 {
                self.shown.0 += d;
                self.shown.1 += 3.0;
            }
            self.alpha.0 += f64::from(g[3].abs_diff(o[3]));
            self.alpha.1 += 1.0;
        }
    }

    fn mean(v: (f64, f64)) -> f64 {
        v.0 / v.1.max(1.0)
    }
}

/// Every game texture whose edit info names alpha-weighted colour mips (most with coverage-preserving alpha):
/// rebuilt by `replace` from its own mip 0 with the filters it names and again with box filters, and every mip
/// from 1 on compared with the game's. The named filters must come closer to the game's mips.
#[cfg(feature = "encode")]
#[test]
#[ignore = "reads the installed game"]
fn named_mip_filters_come_closer_to_the_games_mips() {
    use s2_texture::{AlphaMips, MipFilters};
    let Some(corpus) = Corpus::open() else { return };
    let nth = std::env::var("NTH").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let filter = Filter { extensions: vec!["vtex_c".into()], every_nth: nth, max_per_extension: None };
    let writable = [Format::RGBA8888, Format::BGRA8888, Format::DXT1, Format::DXT5, Format::BC7];
    let mut report = Report::default();
    let mut classes: BTreeMap<String, (MipDistance, MipDistance)> = BTreeMap::new();
    let start = Instant::now();
    corpus.for_each(&filter, |item| {
        let Ok(t) = Texture::parse(item.bytes) else { return };
        let h = t.header().clone();
        let filters = t.mip_filters();
        if filters.is_box() || h.mip_count < 2 || !writable.contains(&h.format) {
            return;
        }
        let class = format!("{} {}", h.format, if filters.alpha == AlphaMips::PreserveCoverage { "alpha test" } else { "translucent" });
        if !(h.width.is_power_of_two() && h.height.is_power_of_two()) {
            return report.fail(&class, item.path, "named filters on a size that is not a power of two");
        }
        let Some(top) = t.decode(0, 0).ok().and_then(rgba) else { return report.fail(&class, item.path, "decode") };
        let image = s2_texture::Image::rgba8(u32::from(h.width), u32::from(h.height), top).unwrap();
        let (Ok(named), Ok(boxed)) = (t.replace(0, &image), t.replace_filtered(0, &image, MipFilters::BOX)) else {
            return report.fail(&class, item.path, "replace");
        };
        let (Ok(named), Ok(boxed)) = (Texture::parse(&named), Texture::parse(&boxed)) else { return report.fail(&class, item.path, "parse") };
        let c = classes.entry(class.clone()).or_default();
        for m in 1..h.mip_count {
            let (Some(g), Some(a), Some(b)) =
                (t.decode(m, 0).ok().and_then(rgba), named.decode(m, 0).ok().and_then(rgba), boxed.decode(m, 0).ok().and_then(rgba))
            else {
                return report.fail(&class, item.path, "decode a mip");
            };
            c.0.add(&g, &a);
            c.1.add(&g, &b);
        }
        c.0.n += 1;
        c.1.n += 1;
        report.pass(&class);
    });
    println!("{} textures in {:.1} s\n", report.passed() + report.failed(), start.elapsed().as_secs_f64());
    report.print();
    println!("{:<24} {:>5} {:>17} {:>17} {:>17}", "class (named / box)", "n", "RGB |d|", "RGB |d| shown", "alpha |d|");
    for (k, (named, boxed)) in &classes {
        let pair = |a: (f64, f64), b: (f64, f64)| format!("{:.3} / {:.3}", MipDistance::mean(a), MipDistance::mean(b));
        println!("{k:<24} {:>5} {:>17} {:>17} {:>17}", named.n, pair(named.rgb, boxed.rgb), pair(named.shown, boxed.shown), pair(named.alpha, boxed.alpha));
    }
    report.assert_all_pass();
    // DXT1 keeps no alpha, so the weights are gone and the named filters give the box mips back.
    for (k, (named, boxed)) in classes.iter().filter(|(k, (n, _))| n.n >= 10 && !k.starts_with("DXT1")) {
        assert!(MipDistance::mean(named.shown) < MipDistance::mean(boxed.shown), "{k}: shown colour not closer");
        if k.ends_with("alpha test") {
            assert!(MipDistance::mean(named.alpha) < MipDistance::mean(boxed.alpha), "{k}: alpha not closer");
        }
    }
}

/// A fill size smaller than the stored size is what is shown only when the stored size pads it.
#[test]
#[ignore = "reads the installed game"]
fn a_packed_texture_is_shown_whole() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vtex_c".into()], every_nth: 1, max_per_extension: None };
    let mut report = Report::default();
    let (mut cut, mut whole) = (0usize, 0usize);
    let start = Instant::now();
    corpus.for_each(&filter, |item| {
        let Ok(t) = Texture::parse(item.bytes) else { return };
        let stored = (t.header().width, t.header().height);
        let Some(fill) = t.fill_size().filter(|&f| f != stored) else { return };
        let shown = t.display_size();
        if fill.0 == 0 || fill.1 == 0 || fill.0 > stored.0 || fill.1 > stored.1 {
            if shown != stored {
                report.fail("unusable fill", item.path, &format!("shown {shown:?}, stored {stored:?}"));
            }
        } else if shown == fill {
            cut += 1;
            report.pass("padded");
        } else if shown == stored {
            whole += 1;
            // Packed textures: several inputs, no interface picture.
            let edit = t.resource().find(s2_resource::FourCC::RED2).and_then(|b| s2_kv3::decode(b.1).ok());
            let inputs = edit.map_or(0, |d| format!("{:?}", d.root).matches("m_nFileCRC").count());
            if inputs >= 2 && !item.path.starts_with("panorama/") {
                report.pass("packed");
            } else {
                report.fail("packed", item.path, &format!("{inputs} inputs"));
            }
        } else {
            report.fail("neither", item.path, &format!("shown {shown:?}, stored {stored:?}, fill {fill:?}"));
        }
    });
    println!("{cut} shown at the fill size, {whole} whole, in {:.1} s", start.elapsed().as_secs_f64());
    report.print();
    report.assert_all_pass();
    assert_eq!((cut, whole), (5563, 139));
}

#[cfg(feature = "encode")]
/// Every game texture of a format that keeps alpha (BC7, DXT5 but YCoCg, RGBA8888, BGRA8888) with a thumbnail: its
/// thumbnail and mean alpha follow its picture's, 0 when the picture has none (no alpha input, encoded as at most 4).
/// Exactly six textures break the rule, each named in [`ALPHA_EXCEPTIONS`]; any other one fails the gate.
const ALPHA_EXCEPTIONS: [(&str, &str); 6] = [
    ("noise_plasma_psd_78be6b60", "unexplained: every mip and the thumbnail have alpha 0 but the stored mean alpha is 1"),
    ("chrono_darkgrey_vmat_g_tcolor_6a1457b", "an alpha input of at most 2 (mean 0.008), so the gate's cut of 4 calls it none"),
    ("turret_color_psd_d821d46e", "an alpha input of at most 3 in the mip (7 in the thumbnail), so the cut of 4 calls it none"),
    ("air_ship_04_lower_color_psd_2db69441", "an alpha input of at most 1 (mean 0.0004), so the cut of 4 calls it none"),
    ("ground_ship_04_lower_color_psd_50aa0832", "the same picture alpha as air_ship_04_lower_color"),
    ("reticlecenter_unicorn_psd", "a few opaque texels (mean 0.0007) that the thumbnail's 32x32 resample steps over"),
];

#[cfg(feature = "encode")]
#[test]
#[ignore = "reads the installed game"]
fn thumbnail_and_mean_alpha_follow_the_pictures() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vtex_c".into()], every_nth: 1, max_per_extension: None };
    let kept = [Format::BC7, Format::DXT5, Format::RGBA8888, Format::BGRA8888];
    let mut report = Report::default();
    let (mut shown, mut mean_close) = (0usize, 0usize);
    let mut broke = Vec::new();
    corpus.for_each(&filter, |item| {
        let Ok(t) = Texture::parse(item.bytes) else { return };
        let h = t.header().clone();
        if !kept.contains(&h.format) || t.is_ycocg() {
            return;
        }
        let Some(thumb) = thumbnail(&t) else { return };
        let Ok(layout) = t.layout() else { return };
        // The thumbnail's source: the smallest mip with both sides at least 32, else mip 0.
        let mip = layout.levels.iter().filter(|l| l.width >= 32 && l.height >= 32).map(|l| l.mip).max().unwrap_or(0);
        let (Some(px), Some(last)) = (t.decode(mip, 0).ok().and_then(rgba), layout.levels.last().and_then(|l| t.decode(l.mip, 0).ok()).and_then(rgba)) else {
            return;
        };
        let clear = px.chunks(4).all(|p| p[3] <= 4);
        let dark = thumb.chunks(4).all(|p| p[3] == 0);
        let group = format!("{} {}", h.format, if clear { "no alpha" } else { "alpha" });
        if dark != clear {
            broke.push(item.path.to_string());
            return report.fail(&group, item.path, if dark { "thumbnail alpha 0 over a picture with alpha" } else { "thumbnail alpha over a picture without" });
        }
        if (h.reflectivity[3] == 0.0) != clear {
            broke.push(item.path.to_string());
            return report.fail(&group, item.path, &format!("mean alpha {}", h.reflectivity[3]));
        }
        report.pass(&group);
        if !clear {
            shown += 1;
            let mean = last.chunks(4).map(|p| f64::from(p[3])).sum::<f64>() / (last.len() / 4) as f64 / 255.0;
            mean_close += usize::from((mean - f64::from(h.reflectivity[3])).abs() <= 0.02);
        }
    });
    report.print();
    println!("{shown} with alpha: mean alpha within 0.02 of the smallest mip's in {mean_close}");
    let named = |path: &str| ALPHA_EXCEPTIONS.iter().any(|(name, _)| path.contains(name));
    let unknown: Vec<_> = broke.iter().filter(|p| !named(p)).collect();
    let missing: Vec<_> = ALPHA_EXCEPTIONS.iter().filter(|(name, _)| !broke.iter().any(|p| p.contains(name))).collect();
    assert!(unknown.is_empty() && missing.is_empty(), "new exceptions {unknown:?}, listed ones that pass {missing:?}");
}
