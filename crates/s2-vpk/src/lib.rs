//! Reader for Valve VPK archives (versions 1 and 2) and a writer for addon VPKs.
//!
//! A VPK set is one `*_dir.vpk` file (header + file tree) plus numbered data
//! archives (`*_000.vpk`, `*_001.vpk`, ...). Small files may be embedded in the
//! dir file itself, and any file may carry a "preload" blob inside the tree.

mod archive;
mod dirs;
mod entry;
mod error;
mod index;
mod layers;
mod search;
mod sections;
mod tree;
mod writer;

#[cfg(test)]
mod testutil;

pub use archive::VpkArchive;
pub use dirs::{DirListing, FolderInfo};
pub use entry::{Entries, EntryIter, VpkEntry};
pub use error::{NamePart, Result, VpkError};
pub use layers::{LayeredListing, Layers, Origin, PackedFiles};
pub use sections::{ChunkHash, HashKind, Header, Sections, Trailer, TrailerCheck};
pub use writer::{write_vpk, VpkWriter, WriteSummary};

pub const VPK_SIGNATURE: u32 = 0x55AA_1234;
/// `archive_index` value meaning "data lives in the dir file after the tree".
pub const EMBEDDED_ARCHIVE: u16 = 0x7FFF;

/// CRC-32 (IEEE), the checksum VPK stores per file.
pub fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{build, sample, tf, tmp_dir};
    use std::path::PathBuf;

    #[test]
    fn crc32_known_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn lists_and_reads_every_storage_kind() {
        let dir = tmp_dir("read");
        let vpk = VpkArchive::open(build(&dir, &sample(), 2)).unwrap();
        assert_eq!(vpk.version(), 2);
        assert_eq!(vpk.entries().len(), 4);

        for f in sample() {
            let e = vpk.get(f.path).unwrap_or_else(|| panic!("missing {}", f.path));
            assert_eq!(e.size() as usize, f.data.len(), "{}", f.path);
            assert_eq!(vpk.read_verified(e).unwrap(), f.data, "{}", f.path);
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn entries_are_views_into_one_table() {
        let dir = tmp_dir("views");
        let vpk = VpkArchive::open(build(&dir, &sample(), 2)).unwrap();
        let e = vpk.get("particles/ult.vpcf_c").unwrap();
        assert_eq!((e.preload(), e.length(), e.archive_index(), e.extension()), (&b"PRELOAD"[..], 4, 0, "vpcf_c"));
        assert_eq!(e.crc(), crc32(b"PRELOADbody"));
        let all = vpk.entries();
        assert_eq!(all.iter().len(), 4);
        assert!(all.get(all.len()).is_none());
        for e in all {
            assert_eq!(vpk.get(e.path()).map(|x| x.path()), Some(e.path()));
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn keeps_reading_the_data_archive_it_opened() {
        let dir = tmp_dir("kept");
        let vpk = VpkArchive::open(build(&dir, &sample(), 2)).unwrap();
        let e = vpk.get("sounds/vo/abrams/hello.vsnd_c").unwrap();
        assert_eq!(vpk.read(e).unwrap(), b"HELLO-AUDIO");
        // Steam replaces the archive while it is open.
        let fresh = dir.join("fresh.vpk");
        std::fs::write(&fresh, [0u8; 64]).unwrap();
        std::fs::rename(&fresh, dir.join("pak01_000.vpk")).unwrap();
        assert_eq!(vpk.read(e).unwrap(), b"HELLO-AUDIO");
        drop(vpk);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn reads_from_many_threads() {
        let dir = tmp_dir("threads");
        let vpk = VpkArchive::open(build(&dir, &sample(), 2)).unwrap();
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for f in sample() {
                        assert_eq!(vpk.read_verified(vpk.get(f.path).unwrap()).unwrap(), f.data);
                    }
                });
            }
        });
        drop(vpk);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn extension_comes_from_the_file_name_only() {
        let dir = tmp_dir("ext");
        let out = dir.join("pak01_dir.vpk");
        write_vpk(&out, &[("a.b/readme".into(), vec![1]), ("a.b/c.txt".into(), vec![2]), ("top.vpcf_c".into(), vec![3])]).unwrap();
        let v = VpkArchive::open(&out).unwrap();
        let ext = |p: &str| v.get(p).unwrap().extension();
        assert_eq!((ext("a.b/readme"), ext("a.b/c.txt"), ext("top.vpcf_c")), ("", "txt", "vpcf_c"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn reads_v1_header() {
        let dir = tmp_dir("v1");
        let vpk = VpkArchive::open(build(&dir, &sample(), 1)).unwrap();
        assert_eq!(vpk.version(), 1);
        let e = vpk.get("sounds/vo/abrams/bye.vsnd_c").unwrap();
        assert_eq!(vpk.read(e).unwrap(), b"BYE-AUDIO!!");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn search_is_case_insensitive() {
        let dir = tmp_dir("search");
        let vpk = VpkArchive::open(build(&dir, &sample(), 2)).unwrap();
        let hits: Vec<_> = vpk.search("ABRAMS").map(|e| e.path()).collect();
        assert_eq!(hits.len(), 2);
        assert_eq!(vpk.search("").count(), 4);
        assert_eq!(vpk.search("vpcf").count(), 1);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn read_dir_lists_one_level() {
        let dir = tmp_dir("readdir");
        let vpk = VpkArchive::open(build(&dir, &sample(), 2)).unwrap();

        let root = vpk.read_dir("");
        assert_eq!(root.folders, vec![FolderInfo { name: "particles".into(), file_count: 1 }, FolderInfo { name: "sounds".into(), file_count: 2 },]);
        assert_eq!(root.files.iter().map(|e| e.path()).collect::<Vec<_>>(), ["readme"]);

        let vo = vpk.read_dir("sounds/vo/");
        assert_eq!(vo.folders, vec![FolderInfo { name: "abrams".into(), file_count: 2 }]);
        assert!(vo.files.is_empty());

        let abrams = vpk.read_dir("/sounds/vo/abrams");
        assert!(abrams.folders.is_empty());
        assert_eq!(abrams.files.iter().map(|e| e.path()).collect::<Vec<_>>(), ["sounds/vo/abrams/bye.vsnd_c", "sounds/vo/abrams/hello.vsnd_c"]);

        // a folder name that is only a prefix of another must not match
        assert!(vpk.read_dir("sound").folders.is_empty());
        assert!(vpk.read_dir("nope").files.is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn extract_keeps_folders() {
        let dir = tmp_dir("extract");
        let vpk = VpkArchive::open(build(&dir, &sample(), 2)).unwrap();
        let out = dir.join("out");
        let e = vpk.get("sounds/vo/abrams/hello.vsnd_c").unwrap();
        let written = vpk.extract(e, &out).unwrap();
        assert_eq!(written, out.join("sounds/vo/abrams/hello.vsnd_c"));
        assert_eq!(std::fs::read(written).unwrap(), b"HELLO-AUDIO");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_path_traversal() {
        for bad in ["../evil.txt", "/abs/evil.txt", "a/../../evil.txt", ""] {
            assert!(crate::entry::safe_relative_path(bad).is_none(), "{bad:?} should be rejected");
        }
        assert_eq!(crate::entry::safe_relative_path("a/b.txt").unwrap(), PathBuf::from("a/b.txt"));
    }

    #[test]
    fn detects_corruption_and_bad_input() {
        let dir = tmp_dir("bad");
        let dir_path = build(&dir, &sample(), 2);

        // flip a byte in the data archive -> CRC mismatch
        let pak = dir.join("pak01_000.vpk");
        let mut bytes = std::fs::read(&pak).unwrap();
        bytes[0] ^= 0xFF;
        std::fs::write(&pak, bytes).unwrap();
        let vpk = VpkArchive::open(&dir_path).unwrap();
        let e = vpk.get("sounds/vo/abrams/hello.vsnd_c").unwrap();
        assert!(matches!(vpk.read_verified(e), Err(VpkError::CrcMismatch { .. })));

        // missing archive (an archive read before keeps its data, so open again)
        drop(vpk);
        std::fs::remove_file(&pak).unwrap();
        let vpk = VpkArchive::open(&dir_path).unwrap();
        let e = vpk.get("sounds/vo/abrams/hello.vsnd_c").unwrap();
        assert!(matches!(vpk.read(e), Err(VpkError::MissingArchive(_))));

        // not a vpk
        let junk = dir.join("junk_dir.vpk");
        std::fs::write(&junk, [0u8; 64]).unwrap();
        assert!(matches!(VpkArchive::open(&junk), Err(VpkError::BadSignature(0))));

        // truncated tree
        let full = std::fs::read(&dir_path).unwrap();
        let cut = dir.join("cut_dir.vpk");
        std::fs::write(&cut, &full[..40]).unwrap();
        assert!(matches!(VpkArchive::open(&cut), Err(VpkError::Truncated)));
        std::fs::remove_dir_all(dir).ok();
    }

    /// game: model + 2 voice files + a particle; mod: swapped model + one edited voice file.
    fn layered(tag: &str) -> (Layers, PathBuf, PathBuf) {
        let root = tmp_dir(tag);
        let (gd, md) = (root.join("game"), root.join("mod"));
        std::fs::create_dir_all(&gd).unwrap();
        std::fs::create_dir_all(&md).unwrap();
        let g = build(
            &gd,
            &[
                tf("models/hero.vmdl_c", b"GAME-MODEL"),
                tf("sounds/vo/a.vsnd_c", b"GAME-A"),
                tf("sounds/vo/b.vsnd_c", b"GAME-B"),
                tf("particles/p.vpcf_c", b"GAME-P"),
            ],
            2,
        );
        let m = build(&md, &[tf("models/hero.vmdl_c", b"MOD-MODEL"), tf("sounds/vo/a.vsnd_c", b"MOD-A")], 2);
        (Layers::new(VpkArchive::open(&m).unwrap(), Some(VpkArchive::open(&g).unwrap())), root, g)
    }

    #[test]
    fn pack_omits_defaults_and_preserves_new_paths() {
        let (layers, root, game) = layered("mod-pack");
        let edits = std::collections::BTreeMap::from([
            ("models/hero.vmdl_c".into(), b"GAME-MODEL".to_vec()),
            ("sounds/vo/b.vsnd_c".into(), b"GAME-B".to_vec()),
            ("particles/p.vpcf_c".into(), b"EDIT-P".to_vec()),
            ("custom/copy.vsnd_c".into(), b"GAME-B".to_vec()),
        ]);
        let (files, count) = layers.mod_files(edits.clone(), false).unwrap();
        assert_eq!((files.len(), count), (3, 2));
        let out = root.join("output_dir.vpk");
        write_vpk(&out, &files).unwrap();
        let packed = VpkArchive::open(out).unwrap();
        assert!(packed.get("models/hero.vmdl_c").is_none());
        assert!(packed.get("sounds/vo/b.vsnd_c").is_none());
        let installed = Layers::new(packed, Some(VpkArchive::open(game).unwrap()));
        assert_eq!(installed.read("models/hero.vmdl_c").unwrap(), b"GAME-MODEL");
        assert_eq!(installed.read("sounds/vo/a.vsnd_c").unwrap(), b"MOD-A");
        assert_eq!(installed.read("particles/p.vpcf_c").unwrap(), b"EDIT-P");
        assert_eq!(installed.read("custom/copy.vsnd_c").unwrap(), b"GAME-B");
        let (patch, count) = layers.mod_files(edits, true).unwrap();
        assert_eq!((patch.len(), count), (2, 2));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn pack_skips_stock_copies_and_never_bundles_the_open_game() {
        let root = tmp_dir("pack-defaults");
        let dir = root.join("game").join("citadel");
        let addons = dir.join("addons");
        std::fs::create_dir_all(&addons).unwrap();
        let stock = build(&dir, &[tf("ui/a.vtex_c", b"AAA"), tf("ui/b.vtex_c", b"BBB")], 2);
        let addon = build(&addons, &[tf("ui/a.vtex_c", b"AAA"), tf("ui/b.vtex_c", b"XYZ")], 2);
        let game = Layers::new(VpkArchive::open(&stock).unwrap(), None);
        assert!(game.mod_files(Default::default(), false).unwrap().0.is_empty());
        let layers = Layers::new(VpkArchive::open(&addon).unwrap(), Some(VpkArchive::open(stock).unwrap()));
        let (files, count) = layers.mod_files(Default::default(), false).unwrap();
        assert_eq!(files, vec![("ui/b.vtex_c".to_owned(), b"XYZ".to_vec())]);
        assert_eq!(count, 0);
        let standalone = layers.with_base(None);
        assert_eq!(standalone.mod_files(Default::default(), false).unwrap().0.len(), 2);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn only_a_pak_in_game_citadel_counts_as_the_game() {
        let root = tmp_dir("opened-game");
        for (folders, game) in [("game/citadel", true), ("Game/Citadel", true), ("mods/citadel", false), ("citadel", false)] {
            let dir = root.join(folders);
            std::fs::create_dir_all(&dir).unwrap();
            let pak = build(&dir, &[tf("ui/a.vtex_c", b"AAA")], 2);
            assert_eq!(Layers::new(VpkArchive::open(pak).unwrap(), None).opened_game(), game, "{folders}");
            std::fs::remove_dir_all(dir).ok();
        }
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn the_games_pak_is_known_however_its_path_is_spelled() {
        let root = tmp_dir("opened-spelled");
        let dir = root.join("game/citadel");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(root.join("game/bin/win64")).unwrap();
        let pak = build(&dir, &[tf("ui/a.vtex_c", b"AAA")], 2);
        let name = pak.file_name().unwrap().to_str().unwrap();
        for (cwd, path) in [("game", format!("citadel/{name}")), ("game/bin/win64", format!("../../citadel/{name}")), ("game/citadel", name.to_owned())] {
            assert!(crate::layers::is_game_pak(std::path::Path::new(&path), &root.join(cwd)), "{path} in {cwd}");
        }
        assert!(!crate::layers::is_game_pak(std::path::Path::new(&format!("citadel/{name}")), &root));
        let dotted = root.join("game/bin/../citadel").join(name);
        assert!(Layers::new(VpkArchive::open(dotted).unwrap(), None).opened_game());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn pack_callback_sees_only_changed_files_the_game_also_has() {
        let (layers, root, _) = layered("mod-callback");
        let edits = std::collections::BTreeMap::from([
            ("sounds/vo/b.vsnd_c".into(), b"GAME-B".to_vec()), // a byte copy: no need to ask
            ("particles/p.vpcf_c".into(), b"EDIT-P".to_vec()),
            ("custom/new.vsnd_c".into(), b"NEW".to_vec()),
        ]);
        let asked = std::cell::RefCell::new(Vec::new());
        let (files, count) = layers
            .mod_files_with(edits, false, |_, entry, data, edited| {
                asked.borrow_mut().push((entry.path().to_owned(), data.to_vec(), edited));
                !edited && entry.path().starts_with("sounds/vo/")
            })
            .unwrap();
        let mut asked = asked.into_inner();
        asked.sort();
        assert_eq!(
            asked,
            vec![
                ("models/hero.vmdl_c".to_owned(), b"MOD-MODEL".to_vec(), false),
                ("particles/p.vpcf_c".to_owned(), b"EDIT-P".to_vec(), true),
                ("sounds/vo/a.vsnd_c".to_owned(), b"MOD-A".to_vec(), false),
            ]
        );
        let mut paths: Vec<_> = files.iter().map(|f| f.0.as_str()).collect();
        paths.sort();
        assert_eq!((paths, count), (vec!["custom/new.vsnd_c", "models/hero.vmdl_c", "particles/p.vpcf_c"], 2));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn layers_mod_wins_and_game_fills_gaps() {
        let (l, root, _) = layered("layers-get");
        assert_eq!(l.read("models/hero.vmdl_c").unwrap(), b"MOD-MODEL");
        assert_eq!(l.read("sounds/vo/a.vsnd_c").unwrap(), b"MOD-A");
        assert_eq!(l.read("sounds/vo/b.vsnd_c").unwrap(), b"GAME-B");
        assert_eq!(l.read("particles/p.vpcf_c").unwrap(), b"GAME-P");
        assert_eq!(l.origin("sounds/vo/b.vsnd_c"), Some(Origin::Game));
        assert_eq!(l.origin("sounds/vo/a.vsnd_c"), Some(Origin::Mod));
        assert!(l.read("nope.txt").is_err());
        assert_eq!(l.total(), 4); // 2 mod + 2 game-only
        assert_eq!(l.counts(), (2, 2));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn layers_read_and_extract_each_entry_from_its_own_archive() {
        let (l, root, _) = layered("layers-own");
        let out = root.join("out");
        for (path, bytes) in [("sounds/vo/a.vsnd_c", &b"MOD-A"[..]), ("sounds/vo/b.vsnd_c", b"GAME-B")] {
            assert_eq!(std::fs::read(l.extract(path, &out).unwrap()).unwrap(), bytes);
        }
        for (origin, entry) in l.entries() {
            let archive = if origin == Origin::Mod { Some(l.top()) } else { l.base() };
            assert!(archive.unwrap().read(entry).is_ok(), "{}", entry.path());
        }
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn layers_entries_search_and_dirs_merge() {
        let (l, root, _) = layered("layers-merge");
        assert_eq!(l.entries().count(), 4);
        let vo: Vec<_> = l.search("VO/").map(|(o, e)| (o, e.path().to_owned())).collect();
        assert_eq!(vo.len(), 2);
        let top = l.read_dir("");
        let names: Vec<_> = top.folders.iter().map(|f| (f.name.as_str(), f.file_count)).collect();
        assert_eq!(names, vec![("models", 1), ("particles", 1), ("sounds", 2)]);
        let vo = l.read_dir("sounds/vo");
        let rows: Vec<_> = vo.files.iter().map(|(o, e)| (*o, e.path())).collect();
        assert_eq!(rows, vec![(Origin::Mod, "sounds/vo/a.vsnd_c"), (Origin::Game, "sounds/vo/b.vsnd_c"),]);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn layers_extract_and_without_base() {
        let (l, root, g) = layered("layers-extract");
        let out = root.join("out");
        let p = l.extract("particles/p.vpcf_c", &out).unwrap();
        assert_eq!(std::fs::read(p).unwrap(), b"GAME-P");
        // dropping the game layer leaves only the mod's files
        let l = l.with_base(None);
        assert!(!l.has_base());
        assert_eq!(l.total(), 2);
        assert!(l.read("particles/p.vpcf_c").is_err());
        // and it can be put back
        let l = l.with_base(Some(VpkArchive::open(&g).unwrap()));
        assert_eq!(l.total(), 4);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn layers_share_an_archive() {
        let (l, root, _) = layered("layers-shared");
        let game = l.base_arc().unwrap().clone();
        let alone = Layers::shared(game.clone(), None);
        let again = Layers::shared(l.top_arc().clone(), Some(game));
        assert!(std::ptr::eq(alone.top(), l.base().unwrap()) && std::ptr::eq(again.base().unwrap(), alone.top()));
        assert_eq!((again.counts(), again.read("models/hero.vmdl_c").unwrap()), (l.counts(), b"MOD-MODEL".to_vec()));
        drop((l, again));
        assert_eq!(alone.read("models/hero.vmdl_c").unwrap(), b"GAME-MODEL");
        drop(alone);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn writer_round_trips_through_reader() {
        let dir = tmp_dir("writer");
        let out = dir.join("addons").join("pak99_dir.vpk");
        let files = vec![
            ("sounds/vo/a/hello.vsnd_c".to_string(), b"HELLO".to_vec()),
            ("sounds/vo/a/bye.vsnd_c".to_string(), vec![7u8; 5000]),
            ("noext".to_string(), b"X".to_vec()),
            ("top.txt".to_string(), Vec::new()),
            ("sounds/vo/a/hello.vsnd_c".to_string(), b"HELLO2".to_vec()), // duplicate: last wins
        ];
        write_vpk(&out, &files).unwrap();
        let v = VpkArchive::open(&out).unwrap();
        assert_eq!(v.entries().len(), 4);
        for (p, d) in [("sounds/vo/a/hello.vsnd_c", &b"HELLO2"[..]), ("noext", b"X"), ("top.txt", b""), ("sounds/vo/a/bye.vsnd_c", &[7u8; 5000][..])] {
            let e = v.get(p).unwrap_or_else(|| panic!("missing {p}"));
            assert_eq!(v.read_verified(e).unwrap(), d, "{p}");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn open_file_survives_being_moved_and_replaced() {
        let dir = std::env::temp_dir().join(format!("s2-vpk-move-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c) = (dir.join("pak01_dir.vpk"), dir.join("pak02_dir.vpk"), dir.join("new_dir.vpk"));
        write_vpk(&a, &[("x/a.txt".into(), b"one".to_vec())]).unwrap();
        let v = VpkArchive::open(&a).unwrap();
        std::fs::rename(&a, &b).unwrap();
        assert_eq!(v.read(v.get("x/a.txt").unwrap()).unwrap(), b"one");
        // Packing over the opened file still works.
        write_vpk(&c, &[("x/a.txt".into(), b"two".to_vec())]).unwrap();
        std::fs::rename(&c, &b).unwrap();
        assert_eq!(v.read(v.get("x/a.txt").unwrap()).unwrap(), b"one");
        let n = VpkArchive::open(&b).unwrap();
        assert_eq!(n.read(n.get("x/a.txt").unwrap()).unwrap(), b"two");
        drop((v, n));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn writer_rejects_escaping_paths() {
        let dir = tmp_dir("writer-bad");
        let out = dir.join("x_dir.vpk");
        for bad in ["../x.txt", "/abs.txt", "a//b.txt", "a\\b.txt", "C:/x.txt", ""] {
            assert!(write_vpk(&out, &[(bad.to_string(), vec![1])]).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(dir).ok();
    }
}
