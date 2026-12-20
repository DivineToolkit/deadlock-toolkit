//! The image table of every style, layout and dynamic images file against the references the file makes and the
//! images in the archives.
//!
//! cargo test -p s2-panorama --release --all-features --test table -- --ignored --nocapture

mod common;

use std::collections::{BTreeMap, HashMap};

use common::{input_crcs, panorama_files, Archives};
use s2_panorama::link::style_image_refs;
use s2_panorama::table::{rebuild, source_name, ImageInfo};
use s2_panorama::{File, ImageRef, Kind};
use s2_resource::{FourCC, Resource};
use s2_testkit::{Corpus, Report};

// Every REFERENCE_COMPILED name of a layout tree.
fn compiled_refs(v: &s2_kv3::Value, out: &mut Vec<String>) {
    if let Some(members) = v.as_object() {
        if v.get("eType").and_then(|t| t.as_str()) == Some("REFERENCE_COMPILED") {
            if let Some(n) = v.get("name").and_then(|n| n.as_str()) {
                out.push(n.to_owned());
            }
        }
        for (_, m) in members {
            compiled_refs(m, out);
        }
    } else if let Some(items) = v.as_array() {
        for i in items {
            compiled_refs(i, out);
        }
    }
}

/// What the compiler would record for an image in the archives: header size (0x0 for a vector image) and the
/// source CRC from the image's own RED2.
fn image_info(archives: &Archives, cache: &mut HashMap<String, Option<(ImageInfo, bool)>>, path: &str) -> Option<(ImageInfo, bool)> {
    if let Some(hit) = cache.get(path) {
        return *hit;
    }
    let found = archives.read(&format!("{path}_c")).and_then(|bytes| {
        let r = Resource::parse(&bytes).ok()?;
        let (width, height) = if path.ends_with(".vtex") {
            let h = s2_texture::Header::parse(r.data().ok()?).ok()?;
            (h.width, h.height)
        } else {
            (0, 0)
        };
        let crc = r.find(FourCC::RED2).and_then(|(_, b)| input_crcs(b).get(&source_name(path)).copied());
        Some((ImageInfo { width, height, source_crc: crc.unwrap_or(0) }, crc.is_some()))
    });
    cache.insert(path.to_owned(), found);
    found
}

fn same_entries(a: &[ImageRef], b: &[ImageRef]) -> bool {
    let key = |v: &[ImageRef]| {
        let mut k: Vec<_> = v.iter().map(|i| (i.path.clone(), i.width, i.height)).collect();
        k.sort();
        k
    };
    key(a) == key(b)
}

#[test]
#[ignore = "reads the installed game"]
fn tables_rebuild_from_references() {
    let Some(corpus) = Corpus::open() else { return };
    let archives = Archives::open(&corpus);
    let mut cache = HashMap::new();
    let mut plain = Report::default();
    let mut compiler = Report::default();
    let mut order = Report::default();
    let (mut sizes, mut sized, mut crc_same, mut crc_known, mut svg_entries, mut entries) = (0, 0, 0, 0, 0, 0);
    let mut left: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let (mut not_in_vpk, mut textures) = (0, 0);
    let (mut plain_fail, mut crc_fail, mut order_fail, mut rebuilt_fail) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for g in panorama_files(&corpus) {
        if !matches!(g.kind, Kind::Style | Kind::Layout | Kind::DynamicImages) {
            continue;
        }
        let group = g.kind.extension();
        let name = format!("{}:{}", g.archive, g.path);
        let f = File::parse(&g.bytes, g.kind).unwrap();
        let table = f.data().images();
        let refs: Vec<String> = match g.kind {
            Kind::DynamicImages => Vec::new(),
            Kind::Style => style_image_refs(f.data().text().unwrap()).into_iter().map(str::to_owned).collect(),
            _ => {
                let mut out = Vec::new();
                compiled_refs(&s2_kv3::decode(f.block(FourCC::LACO).unwrap()).unwrap().to_value(), &mut out);
                out
            }
        };
        for i in table {
            entries += 1;
            match image_info(&archives, &mut cache, &i.path) {
                Some((info, has_crc)) => {
                    if i.path.ends_with(".vtex") {
                        textures += 1;
                        sized += 1;
                        sizes += usize::from((info.width, info.height) == (i.width, i.height));
                    } else {
                        svg_entries += 1;
                        sizes += usize::from((i.width, i.height) == (0, 0));
                        sized += 1;
                    }
                    if has_crc {
                        crc_known += 1;
                        crc_same += usize::from(Some(info.source_crc) == i.source_crc);
                    }
                }
                None => not_in_vpk += 1,
            }
        }
        if g.kind == Kind::DynamicImages {
            continue;
        }
        // Rebuilt from the body's references: shipped images from the archives, the unshipped (book images) with
        // the entry the compiler made, as their source is not in the game.
        let own = |p: &str| table.iter().find(|i| i.path == p).map(|i| ImageInfo { width: i.width, height: i.height, source_crc: i.source_crc.unwrap_or(0) });
        let all =
            rebuild(
                refs.iter().map(String::as_str),
                |p| if archives.has(&format!("{p}_c")) { image_info(&archives, &mut cache, p).map(|x| x.0) } else { own(p) },
            );
        if same_entries(&all.images, table) {
            plain.pass(group);
            let mut a: Vec<_> = all.images.iter().map(|i| (&i.path, i.source_crc)).collect();
            let mut b: Vec<_> = table.iter().map(|i| (&i.path, i.source_crc)).collect();
            a.sort();
            b.sort();
            if a == b {
                compiler.pass(group);
            } else {
                compiler.fail(group, &name, "a source CRC differs from the image's RED2");
                crc_fail.push(name.clone());
            }
        } else {
            let extra: Vec<String> = all.images.iter().filter(|i| !table.iter().any(|t| t.path == i.path)).map(|i| i.path.clone()).collect();
            let missing: Vec<String> = table.iter().filter(|t| !all.images.iter().any(|i| t.path == i.path)).map(|i| i.path.clone()).collect();
            plain.fail(
                group,
                &name,
                if missing.is_empty() { "the table leaves out shipped images the body names" } else { "the table names images the body does not" },
            );
            left.insert(name.clone(), [extra, missing].concat());
            plain_fail.push(name.clone());
        }
        if table.len() >= 2 {
            let keys: Vec<String> = table.iter().map(|i| source_name(&i.path)).collect();
            if keys.windows(2).all(|w| w[0] <= w[1]) {
                order.pass(group);
            } else {
                order.fail(group, &name, "not in source-name order");
                order_fail.push(name.clone());
            }
            if all.images.iter().map(|i| &i.path).eq(table.iter().map(|i| &i.path)) {
                order.pass("rebuilt order");
            } else {
                order.fail("rebuilt order", &name, "rebuilt order differs");
                rebuilt_fail.push(name.clone());
            }
        }
    }
    println!("rebuilt from the references (paths and sizes):");
    plain.print();
    println!("and with source CRCs from each image's RED2:");
    compiler.print();
    order.print();
    for (f, extra) in &left {
        println!("{f}: not in the table {extra:?}");
    }
    println!("entries {entries}, not in the archives {not_in_vpk}; sizes equal {sizes} of {sized} ({textures} textures, {svg_entries} vsvg at 0x0); source CRC equal to the image's RED2 {crc_same} of {crc_known}");
    assert_eq!(sizes, sized);
    // The known exceptions of this build stay the only ones.
    let popup = "citadel:panorama/styles/popups/popup_settings.vcss_c";
    let keybind = "citadel:panorama/styles/tooltips/citadel_tooltip_keybind_map.vcss_c";
    let tooltip = "citadel:panorama/styles/tooltips/tooltip_base.vcss_c";
    let post_game = "citadel:panorama/styles/post_game/citadel_db_page_post_game_new.vcss_c";
    assert_eq!(plain_fail, [popup, keybind, tooltip]);
    assert_eq!(left[popup].len(), 7);
    assert!(left[keybind].iter().chain(&left[tooltip]).all(|p| p.ends_with("rough_edge_02_png.vtex") || p.ends_with("paper_tile_1k_01_png.vtex")));
    assert_eq!(crc_fail, ["core:panorama/styles/context_menus/context_menu_base.vcss_c", "core:panorama/styles/tooltips/tooltip_base.vcss_c"]);
    assert_eq!(order_fail, [post_game]);
    assert_eq!(rebuilt_fail, [popup, post_game, tooltip]);
    assert_eq!((entries, not_in_vpk, crc_same, crc_known), (3491, 1250, 2233, 2241));
}
