#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::path::{Path, PathBuf};

use dl_game::GameInstall;
use s2_testkit::{Corpus, Filter};

fn tmp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("s2-testkit-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn vpk(path: &Path, files: &[&str]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let files: Vec<(String, Vec<u8>)> = files.iter().map(|f| (f.to_string(), f.as_bytes().to_vec())).collect();
    s2_vpk::write_vpk(path, &files).unwrap();
}

// A fake install with a game VPK and a core VPK.
fn corpus(tag: &str) -> (Corpus, std::path::PathBuf) {
    let root = tmp_dir(tag);
    vpk(
        &root.join("game/citadel/pak01_dir.vpk"),
        &["particles/c.vpcf_c", "particles/a.vpcf_c", "particles/b.vpcf_c", "particles/d.vpcf_c", "models/m.vmdl_c", "readme.txt"],
    );
    vpk(&root.join("game/core/pak01_dir.vpk"), &["materials/x.vmat_c"]);
    (Corpus::at(GameInstall::at(&root).unwrap()), root)
}

fn visit(c: &Corpus, filter: &Filter) -> Vec<String> {
    let mut seen = Vec::new();
    c.for_each(filter, |item| {
        assert_eq!(item.bytes, item.path.as_bytes());
        assert!(item.path.ends_with(item.extension));
        seen.push(format!("{}:{}", item.archive.parent().unwrap().file_name().unwrap().to_string_lossy(), item.path));
    });
    seen
}

#[test]
fn walks_both_archives_by_extension_in_path_order() {
    let (c, root) = corpus("all");
    assert_eq!(c.archives().len(), 2);
    let all = visit(&c, &Filter { every_nth: 1, ..Filter::default() });
    assert_eq!(
        all,
        [
            "citadel:readme.txt",
            "citadel:models/m.vmdl_c",
            "citadel:particles/a.vpcf_c",
            "citadel:particles/b.vpcf_c",
            "citadel:particles/c.vpcf_c",
            "citadel:particles/d.vpcf_c",
            "core:materials/x.vmat_c",
        ]
    );
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn filters_and_samples_the_same_way_every_time() {
    let (c, root) = corpus("sample");
    let only = |every_nth, max| Filter { extensions: vec!["VPCF_C".into()], every_nth, max_per_extension: max };
    assert_eq!(visit(&c, &only(2, None)), ["citadel:particles/a.vpcf_c", "citadel:particles/c.vpcf_c"]);
    assert_eq!(visit(&c, &only(1, Some(1))), ["citadel:particles/a.vpcf_c"]);
    assert_eq!(visit(&c, &only(0, None)).len(), 4);
    std::fs::remove_dir_all(root).ok();
}

#[test]
#[ignore = "reads the installed game"]
fn extension_census() {
    let Some(c) = Corpus::open() else { return };
    for archive in c.archives() {
        let vpk = s2_vpk::VpkArchive::open(&archive).unwrap();
        let mut by_ext: std::collections::BTreeMap<&str, (usize, u64)> = std::collections::BTreeMap::new();
        for e in vpk.entries() {
            let x = by_ext.entry(e.extension()).or_default();
            x.0 += 1;
            x.1 += e.size();
        }
        println!("{} ({} entries)", archive.display(), vpk.entries().len());
        println!("{:<16} {:>8} {:>14}", "extension", "files", "bytes");
        for (ext, (n, bytes)) in &by_ext {
            println!("{ext:<16} {n:>8} {bytes:>14}");
        }
        assert!(!vpk.entries().is_empty());
    }
}

// Drops the 48-byte MD5 trailer and one more byte, so the last file written (`readme.txt`) reads short.
fn truncate_one_byte(path: &Path) {
    let len = std::fs::metadata(path).unwrap().len();
    std::fs::OpenOptions::new().write(true).open(path).unwrap().set_len(len - 48 - 1).unwrap();
}

#[test]
fn unreadable_entry_panics_after_delivering_the_rest() {
    let (c, root) = corpus("unreadable");
    truncate_one_byte(&root.join("game/citadel/pak01_dir.vpk"));
    let seen = std::cell::Cell::new(0usize);
    let walk = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        c.for_each(&Filter { every_nth: 1, ..Filter::default() }, |_| seen.set(seen.get() + 1));
    }));
    let msg = match walk {
        Ok(()) => panic!("walk passed despite an unreadable entry"),
        Err(p) => p.downcast_ref::<String>().cloned().unwrap_or_default(),
    };
    assert_eq!(seen.get(), 6, "{msg}");
    assert!(msg.contains("1 entries could not be read") && msg.contains("readme.txt"), "{msg}");
    std::fs::remove_dir_all(root).ok();
}

#[test]
#[should_panic(expected = "could not be read")]
fn corrupt_archive_panics() {
    let (c, root) = corpus("corrupt");
    std::fs::write(root.join("game/core/pak01_dir.vpk"), b"not a vpk").unwrap();
    c.for_each(&Filter::default(), |_| {});
}

#[test]
fn corrupt_entry_data_panics_after_delivering_the_rest() {
    let (c, root) = corpus("crc");
    let pak = root.join("game/citadel/pak01_dir.vpk");
    let mut bytes = std::fs::read(&pak).unwrap();
    // The full path only appears in the data section, never in the directory tree.
    let needle = b"particles/b.vpcf_c";
    let at = bytes.windows(needle.len()).position(|w| w == needle).unwrap();
    bytes[at] ^= 0xFF;
    std::fs::write(&pak, bytes).unwrap();
    let seen = std::cell::Cell::new(0usize);
    let walk = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        c.for_each(&Filter { every_nth: 1, ..Filter::default() }, |_| seen.set(seen.get() + 1));
    }));
    let msg = match walk {
        Ok(()) => panic!("walk passed despite corrupt entry data"),
        Err(p) => p.downcast_ref::<String>().cloned().unwrap_or_default(),
    };
    assert_eq!(seen.get(), 6, "{msg}");
    assert!(msg.contains("1 entries could not be read") && msg.contains("particles/b.vpcf_c"), "{msg}");
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn walks_loose_files_by_extension_in_path_order() {
    let (c, root) = corpus("loose");
    for (p, body) in
        [("citadel/gameinfo.gi", "g"), ("citadel/resource/b.txt", "b"), ("citadel/resource/a.txt", "a"), ("core/cfg/x.TXT", "x"), ("bin/noext", "n")]
    {
        let path = root.join("game").join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    let mut seen = Vec::new();
    c.for_each_loose(&Filter { extensions: vec!["txt".into(), "gi".into()], ..Filter::default() }, |item| {
        assert_eq!(item.archive, root.join("game"));
        seen.push(format!("{} {} {}", item.extension, item.path, String::from_utf8_lossy(item.bytes)));
    });
    assert_eq!(seen, ["gi citadel/gameinfo.gi g", "txt citadel/resource/a.txt a", "txt citadel/resource/b.txt b", "txt core/cfg/x.TXT x"]);
    let first = Filter { extensions: vec!["txt".into()], every_nth: 1, max_per_extension: Some(1) };
    let mut n = 0;
    c.for_each_loose(&first, |_| n += 1);
    assert_eq!(n, 1);
    std::fs::remove_dir_all(root).ok();
}

fn write_loose(root: &Path, files: &[&str]) {
    for p in files {
        let path = root.join("game").join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, p.as_bytes()).unwrap();
    }
}

fn read_message(c: &Corpus, filter: &Filter) -> (Vec<String>, String) {
    let seen = std::cell::RefCell::new(Vec::new());
    let walk = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        c.for_each_loose(filter, |item| seen.borrow_mut().push(item.path.to_owned()));
    }));
    let msg = match walk {
        Ok(()) => String::new(),
        Err(p) => p.downcast_ref::<String>().cloned().unwrap_or_default(),
    };
    (seen.into_inner(), msg)
}

#[test]
fn loose_walk_with_no_filter_visits_extensionless_files() {
    let (c, root) = corpus("loose-all");
    write_loose(&root, &["bin/noext", "a.txt"]);
    let (seen, msg) = read_message(&c, &Filter::default());
    assert_eq!(msg, "");
    assert_eq!(seen, ["bin/noext", "a.txt", "citadel/pak01_dir.vpk", "core/pak01_dir.vpk"].map(String::from));
    let (seen, _) = read_message(&c, &Filter { extensions: vec!["txt".into()], ..Filter::default() });
    assert_eq!(seen, ["a.txt"].map(String::from));
    std::fs::remove_dir_all(root).ok();
}

#[cfg(any(unix, windows))]
fn link(target: &Path, at: &Path, dir: bool) -> bool {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, at);
    #[cfg(windows)]
    let made = if dir { std::os::windows::fs::symlink_dir(target, at) } else { std::os::windows::fs::symlink_file(target, at) };
    #[cfg(unix)]
    let _ = dir;
    made.is_ok()
}

// Tests that need links or odd names stop here with a printed reason when the machine cannot make them.
fn skipped(what: &str, root: PathBuf) {
    eprintln!("skipped: cannot create {what} on this machine");
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn loose_walk_follows_links_inside_the_install_once_and_reports_a_broken_one() {
    let (c, root) = corpus("loose-links");
    write_loose(&root, &["real/a.txt", "real/sub/b.txt"]);
    let game = root.join("game");
    let all = [
        link(&game.join("real/a.txt"), &game.join("linked.txt"), false),
        link(&game.join("real/sub"), &game.join("linked_dir"), true),
        link(&game, &game.join("real/back"), true),
        link(&game.join("real/sub"), &game.join("again"), true),
    ];
    if all.contains(&false) {
        return skipped("links", root);
    }
    let (seen, msg) = read_message(&c, &Filter { extensions: vec!["txt".into()], ..Filter::default() });
    assert_eq!(msg, "");
    assert_eq!(seen, ["real/a.txt", "real/sub/b.txt"].map(String::from), "each file once, by its real path");
    std::fs::remove_file(game.join("real/a.txt")).unwrap();
    let (_, msg) = read_message(&c, &Filter::default());
    assert!(msg.contains("broken link"), "{msg}");
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn loose_walk_does_not_follow_a_folder_link_out_of_the_install() {
    let (c, root) = corpus("loose-out");
    let outside = tmp_dir("loose-out-outside");
    std::fs::write(outside.join("c.txt"), "c").unwrap();
    write_loose(&root, &["a.txt"]);
    if !link(&outside, &root.join("game/linked_dir"), true) {
        std::fs::remove_dir_all(outside).ok();
        return skipped("links", root);
    }
    for filter in [Filter { extensions: vec!["txt".into()], ..Filter::default() }, Filter::default()] {
        let (seen, msg) = read_message(&c, &filter);
        assert!(seen.iter().all(|p| !p.contains("c.txt")), "{seen:?}");
        assert!(msg.contains("1 entries could not be read") && msg.contains("leaves the install"), "{msg}");
    }
    std::fs::remove_dir_all(outside).ok();
    std::fs::remove_dir_all(root).ok();
}

fn odd_name() -> std::ffi::OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        std::ffi::OsString::from_vec(b"odd\xFF".to_vec())
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        std::ffi::OsString::from_wide(&[0x6F, 0xD800])
    }
}

#[test]
fn loose_walk_reports_a_folder_link_with_an_odd_name_with_or_without_a_filter() {
    let (c, root) = corpus("loose-odd-link");
    write_loose(&root, &["real/a.txt"]);
    let game = root.join("game");
    if !link(&game.join("real"), &game.join(odd_name()), true) {
        return skipped("a link with a name that is not UTF-8", root);
    }
    for filter in [Filter { extensions: vec!["txt".into()], ..Filter::default() }, Filter::default()] {
        let (seen, msg) = read_message(&c, &filter);
        assert!(seen.iter().all(|p| p.ends_with("pak01_dir.vpk") || p == "real/a.txt"), "{seen:?}");
        assert!(msg.contains("1 entries could not be read") && msg.contains("not valid UTF-8"), "{msg}");
    }
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn loose_walk_reports_names_that_are_not_utf8_when_nothing_filters_them() {
    let (c, root) = corpus("loose-utf8");
    write_loose(&root, &["a.txt"]);
    #[cfg(unix)]
    let odd = {
        use std::os::unix::ffi::OsStringExt;
        std::ffi::OsString::from_vec(b"b.t\xFFt".to_vec())
    };
    #[cfg(windows)]
    let odd = {
        use std::os::windows::ffi::OsStringExt;
        std::ffi::OsString::from_wide(&[0x62, 0x2E, 0xD800])
    };
    if std::fs::write(root.join("game").join(&odd), b"x").is_err() {
        return skipped("a file with a name that is not UTF-8", root);
    }
    let (seen, msg) = read_message(&c, &Filter::default());
    assert_eq!(seen, ["a.txt", "citadel/pak01_dir.vpk", "core/pak01_dir.vpk"].map(String::from));
    assert!(msg.contains("1 entries could not be read") && msg.contains("not valid UTF-8"), "{msg}");
    let (seen, msg) = read_message(&c, &Filter { extensions: vec!["txt".into()], ..Filter::default() });
    assert_eq!((seen, msg), (["a.txt"].map(String::from).to_vec(), String::new()));
    std::fs::remove_dir_all(root).ok();
}
