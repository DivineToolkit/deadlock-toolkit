//! Search paths as the engine mounts them from `gameinfo.gi`.

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::path::Path;

use dl_game::gameinfo::{engine_path, mount_order, reads_as_game, search_paths, Kind, SearchPath, Settings};

const GAME: &str = r"C:\Steam\Deadlock\game";

const GAMEINFO: &str = r#""GameInfo"
{
	game 		"citadel"
	FileSystem
	{
		//
		// Search paths are relative to the exe directory\..\
		//
		SearchPaths
		{
			Game_UILanguage		citadel_*LANGUAGE*
			Game_LowViolence	citadel_lv
			Game				citadel/addons
			Mod     citadel
			Write   citadel
			Game				citadel
			Game				core
		}
	}
}
"#;

fn paths(gi: &str, s: &Settings) -> Vec<(String, String)> {
    search_paths(gi.as_bytes(), None, Path::new(GAME), s).unwrap().into_iter().map(|p| (p.id, p.path)).collect()
}

fn game(gi: &str) -> Vec<String> {
    search_paths(gi.as_bytes(), None, Path::new(GAME), &Settings::default()).unwrap().into_iter().filter(|p| p.id == "GAME").map(|p| p.path).collect()
}

fn with(lines: &str) -> String {
    format!("\"GameInfo\"\n{{\n\tFileSystem\n\t{{\n\t\tSearchPaths\n\t\t{{\n{lines}\n\t\t}}\n\t}}\n}}\n")
}

#[test]
fn the_shipped_layout() {
    let p = paths(GAMEINFO, &Settings::default());
    let g = |s: &str| format!(r"{GAME}\{s}");
    assert_eq!(
        p,
        [
            ("GAME".into(), g(r"citadel\addons\")),
            ("GAMEBIN".into(), g(r"citadel\addons\bin\win64\")),
            ("GAMEBIN".into(), g(r"citadel\addons\bin\")),
            ("MOD".into(), g(r"citadel\")),
            ("DEFAULT_WRITE_PATH".into(), g(r"citadel\")),
            ("GAME".into(), g(r"citadel\")),
            ("GAMEBIN".into(), g(r"citadel\bin\win64\")),
            ("GAMEBIN".into(), g(r"citadel\bin\")),
            ("GAME".into(), g(r"core\")),
            ("GAMEBIN".into(), g(r"core\bin\win64\")),
            ("GAMEBIN".into(), g(r"core\bin\")),
        ]
    );
}

#[test]
fn language_and_low_violence_paths() {
    let german = Settings::default().with_language("german");
    assert_eq!(game(GAMEINFO).len(), 3);
    let p = search_paths(GAMEINFO.as_bytes(), None, Path::new(GAME), &german).unwrap();
    assert_eq!(p[0].path, format!(r"{GAME}\citadel_german\"));
    assert_eq!(p[0].key, "Game_UILanguage");
    let lv = search_paths(GAMEINFO.as_bytes(), None, Path::new(GAME), &Settings::default().with_low_violence(true)).unwrap();
    assert_eq!(lv[0].path, format!(r"{GAME}\citadel_lv\"));
    // A language line without the marker is skipped.
    let p = search_paths(with("Game_UILanguage citadel_x\nGame citadel").as_bytes(), None, Path::new(GAME), &german).unwrap();
    assert_eq!(p.iter().filter(|p| p.id == "GAME").count(), 2);
}

#[test]
fn keys_match_whole_and_ignore_case() {
    assert_eq!(game(&with("GAME citadel\ngame core")).len(), 2);
    for other in ["Game+Mod citadel", "Games citadel", "Mod citadel", "AddonRoot citadel_addons", "Write citadel", "\"Game\" { }"] {
        assert!(game(&with(other)).iter().all(|p| p.ends_with(r"core\")), "{other}");
    }
}

#[test]
fn core_is_always_mounted_last() {
    assert_eq!(game(&with("Game citadel")), [format!(r"{GAME}\citadel\"), format!(r"{GAME}\core\")]);
}

#[test]
fn values_are_normalised_like_the_engine() {
    for v in ["citadel/addons", r"citadel\addons", "citadel/addons/", "citadel//addons", "./citadel/./addons", "citadel/x/../addons", "\"citadel/addons\""] {
        assert_eq!(game(&with(&format!("Game {v}")))[0], format!(r"{GAME}\citadel\addons\"), "{v}");
    }
    // No escapes: a backslash stays a backslash.
    assert_eq!(game(&with(r#"Game "citadel\\addons""#))[0], format!(r"{GAME}\citadel\addons\"));
    assert_eq!(game(&with(r#"Game "citadel\addons\""#))[0], format!(r"{GAME}\citadel\addons\"));
    assert_eq!(engine_path(Path::new(GAME), "a/../../b"), r"C:\Steam\Deadlock\b\");
    assert_eq!(engine_path(Path::new(GAME), ""), format!(r"{GAME}\"));
}

#[test]
fn conditions_drop_lines() {
    let g = game(&with("Game citadel/addons [$WIN32]\nGame citadel_osx [$OSX]\nGame citadel_x [!$WIN32]\nGame citadel"));
    assert_eq!(g, [format!(r"{GAME}\citadel\addons\"), format!(r"{GAME}\citadel\"), format!(r"{GAME}\core\")]);
}

#[test]
fn a_branch_file_replaces_the_search_paths() {
    let branch = with("Game citadel_beta");
    let p = search_paths(GAMEINFO.as_bytes(), Some(branch.as_bytes()), Path::new(GAME), &Settings::default()).unwrap();
    let g: Vec<_> = p.iter().filter(|p| p.id == "GAME").map(|p| p.path.as_str()).collect();
    assert_eq!(g, [format!(r"{GAME}\citadel_beta\"), format!(r"{GAME}\core\")]);
    // One without search paths changes nothing.
    let branch = "\"GameInfo\" { FileSystem { SteamAppId 1422450 } }";
    let p = search_paths(GAMEINFO.as_bytes(), Some(branch.as_bytes()), Path::new(GAME), &Settings::default()).unwrap();
    assert_eq!(p.iter().filter(|p| p.id == "GAME").count(), 3);
}

#[test]
fn mounted_for_reading_as_game() {
    let p = search_paths(GAMEINFO.as_bytes(), None, Path::new(GAME), &Settings::default()).unwrap();
    assert!(reads_as_game(&p, Path::new(r"C:\Steam\Deadlock\game\citadel\addons")));
    assert!(reads_as_game(&p, Path::new(r"c:/steam/deadlock/GAME/Citadel/Addons/")));
    assert!(!reads_as_game(&p, Path::new(r"C:\Steam\Deadlock\game\citadel\addons\x")));
    let off = search_paths(with("Game citadel").as_bytes(), None, Path::new(GAME), &Settings::default()).unwrap();
    assert!(!reads_as_game(&off, Path::new(r"C:\Steam\Deadlock\game\citadel\addons")));
}

#[test]
fn paks_come_before_loose_files() {
    let p = search_paths(GAMEINFO.as_bytes(), None, Path::new(GAME), &Settings::default()).unwrap();
    let listing = |dir: &str| -> Vec<String> {
        if dir.ends_with(r"addons\") {
            ["pak02_dir.vpk", "pak00_dir.vpk", "PAK07_DIR.VPK", "pak1_dir.vpk", "pak03_dir.vpk.off", "readme.txt"].map(String::from).to_vec()
        } else if dir.ends_with(r"citadel\") || dir.ends_with(r"core\") {
            vec!["pak01_dir.vpk".into(), "pak01_000.vpk".into()]
        } else {
            Vec::new()
        }
    };
    let order: Vec<SearchPath> = mount_order(&p, listing);
    let game: Vec<(String, Kind)> = order.iter().filter(|m| m.id == "GAME").map(|m| (m.path.clone(), m.kind)).collect();
    let g = |s: &str| format!(r"{GAME}\{s}");
    assert_eq!(
        game,
        [
            (g(r"citadel\addons\pak02.vpk"), Kind::Pak(2)),
            (g(r"citadel\addons\pak07.vpk"), Kind::Pak(7)),
            (g(r"citadel\pak01.vpk"), Kind::Pak(1)),
            (g(r"core\pak01.vpk"), Kind::Pak(1)),
            (g(r"citadel\addons\"), Kind::Folder),
            (g(r"citadel\"), Kind::Folder),
            (g(r"core\"), Kind::Folder),
        ]
    );
}

#[test]
fn a_vpk_value_is_mounted_as_a_pak() {
    let p = search_paths(with("Game citadel/extra.vpk").as_bytes(), None, Path::new(GAME), &Settings::default()).unwrap();
    assert_eq!(p[0].kind, Kind::Vpk);
    assert_eq!(p[0].path, format!(r"{GAME}\citadel\extra.vpk"));
}

#[test]
fn broken_files_are_errors() {
    assert!(search_paths(b"\"GameInfo\" {", None, Path::new(GAME), &Settings::default()).is_err());
    assert!(search_paths(GAMEINFO.as_bytes(), Some(b"\"GameInfo\" {"), Path::new(GAME), &Settings::default()).is_err());
}

fn ids(gi: &str, branch: Option<&str>, s: &Settings, id: &str) -> Vec<String> {
    let base = engine_path(Path::new(GAME), "");
    search_paths(gi.as_bytes(), branch.map(str::as_bytes), Path::new(GAME), s)
        .unwrap()
        .into_iter()
        .filter(|p| p.id == id)
        .map(|p| p.path.strip_prefix(&base).unwrap_or(&p.path).to_owned())
        .collect()
}

#[test]
fn only_the_first_write_counts() {
    let s = Settings::default();
    assert_eq!(ids(&with("Write w1\nGame citadel\nWrite w2"), None, &s, "DEFAULT_WRITE_PATH"), [r"w1\"]);
    // Without one, the first `Game` is the write path.
    assert_eq!(ids(&with("Game g1\nGame g2"), None, &s, "DEFAULT_WRITE_PATH"), [r"g1\"]);
}

#[test]
fn the_default_mod_is_the_first_game() {
    let s = Settings::default();
    assert_eq!(ids(&with("Game g1\nGame g2"), None, &s, "MOD"), [r"g1\"]);
    assert_eq!(ids(&with("Game g1\nMod m\nGame g2"), None, &s, "MOD"), [r"m\"]);
}

#[test]
fn the_audio_language_decides_audio_lines() {
    let lines = with("Game_AudioLanguage a_*LANGUAGE*\nGame_UILanguage u_*language*\nGame citadel");
    let audio_only = Settings::default().with_audio_language("german");
    assert_eq!(ids(&lines, None, &audio_only, "GAME"), [r"a_german\", r"citadel\", r"core\"]);
    let ui = Settings::default().with_language("french");
    assert_eq!(ids(&lines, None, &ui, "GAME"), [r"a_french\", r"u_french\", r"citadel\", r"core\"]);
    let both = Settings::default().with_language("french").with_audio_language("english");
    assert_eq!(ids(&lines, None, &both, "GAME"), [r"u_french\", r"citadel\", r"core\"]);
}

#[test]
fn the_first_kept_root_block_is_read() {
    let s = Settings::default();
    let two = format!("{}{}", with("Game first"), with("Game second"));
    assert_eq!(ids(&two, None, &s, "GAME"), [r"first\", r"core\"]);
    let skipped = format!("\"GameInfo\" [$OSX] {{ FileSystem {{ SearchPaths {{ Game osx }} }} }}\n{}", with("Game second"));
    assert_eq!(ids(&skipped, None, &s, "GAME"), [r"second\", r"core\"]);
}

#[test]
fn conditions_pick_the_file_system_and_search_paths() {
    let s = Settings::default();
    let fs = "\"GameInfo\" { FileSystem [$OSX] { SearchPaths { Game osx } } FileSystem { SearchPaths { Game win } } }";
    assert_eq!(ids(fs, None, &s, "GAME"), [r"win\", r"core\"]);
    let sp = "\"GameInfo\" { FileSystem { SearchPaths [!$WIN32] { Game osx } SearchPaths { Game win } } }";
    assert_eq!(ids(sp, None, &s, "GAME"), [r"win\", r"core\"]);
    // Only the first of each name counts.
    let later = "\"GameInfo\" { FileSystem { SearchPaths { Game one } SearchPaths { Game two } } }";
    assert_eq!(ids(later, None, &s, "GAME"), [r"one\", r"core\"]);
}

#[test]
fn non_tools_lines_follow_the_setting() {
    let lines = with("Game_NonTools nt\nGame citadel");
    assert_eq!(ids(&lines, None, &Settings::default(), "GAME"), [r"nt\", r"citadel\", r"core\"]);
    assert_eq!(ids(&lines, None, &Settings::default().with_non_tools(false), "GAME"), [r"citadel\", r"core\"]);
}

#[test]
fn a_pak_already_mounted_is_not_added_again() {
    let p = search_paths(with("Game citadel/PAK01.vpk\nGame citadel").as_bytes(), None, Path::new(GAME), &Settings::default()).unwrap();
    let order = mount_order(&p, |dir| if dir.ends_with(r"citadel\") { vec!["pak01_dir.vpk".into(), "pak02_dir.vpk".into()] } else { Vec::new() });
    let game: Vec<(String, Kind)> = order.iter().filter(|m| m.id == "GAME").map(|m| (m.path.clone(), m.kind)).collect();
    let g = |s: &str| format!(r"{GAME}\{s}");
    assert_eq!(
        game,
        [(g(r"citadel\PAK01.vpk"), Kind::Vpk), (g(r"citadel\pak02.vpk"), Kind::Pak(2)), (g(r"citadel\"), Kind::Folder), (g(r"core\"), Kind::Folder)]
    );
}

#[test]
fn search_paths_compare_without_case() {
    assert_eq!(ids(&with("Game citadel\nGame CITADEL\nGame Core"), None, &Settings::default(), "GAME"), [r"citadel\", r"Core\"]);
}

#[test]
fn a_text_pair_at_the_root_fails_the_load() {
    for gi in [format!("\"x\" \"y\"\n{}", with("Game a")), format!("{}\n\"x\" \"y\"", with("Game a")), format!("{}\n\"x\" [$OSX] \"y\"", with("Game a"))] {
        assert!(search_paths(gi.as_bytes(), None, Path::new(GAME), &Settings::default()).is_err(), "{gi}");
    }
    assert!(search_paths(b"", None, Path::new(GAME), &Settings::default()).is_err());
    assert!(search_paths(b"  \n", None, Path::new(GAME), &Settings::default()).unwrap().is_empty());
}

#[test]
fn the_branch_file_merges_as_an_update() {
    let s = Settings::default();
    // The first `SearchPaths` goes; the branch keys then update the next one, a value at a time.
    let main = "\"GameInfo\" { FileSystem { SearchPaths { Game a } SearchPaths { Game b\nWrite w\nGame c } } }";
    assert_eq!(ids(main, Some(&with("Game x")), &s, "GAME"), [r"c\", r"x\", r"core\"]);
    // A branch `FileSystem` that is text replaces the block: nothing is mounted.
    assert!(ids(&with("Game a"), Some("\"GameInfo\" { FileSystem \"none\" }"), &s, "GAME").is_empty());
    // A branch without `SearchPaths` leaves them, other keys merge.
    assert_eq!(ids(&with("Game a"), Some("\"GameInfo\" { FileSystem { Other { } } }"), &s, "GAME"), [r"a\", r"core\"]);
    // A branch adding the file system to a main file without one.
    assert_eq!(ids("\"GameInfo\" { game x }", Some(&with("Game b")), &s, "GAME"), [r"b\", r"core\"]);
    // Text `SearchPaths` in the branch: no lines, only the defaults.
    assert_eq!(ids(&with("Game a"), Some("\"GameInfo\" { FileSystem { SearchPaths \"\" } }"), &s, "GAME"), [r"core\"]);
    // An empty branch file is not read.
    assert_eq!(ids(&with("Game a"), Some(""), &s, "GAME"), [r"a\", r"core\"]);
}

#[test]
fn grouped_folders_skip_paks_a_sibling_has() {
    let folder = |path: &str, id: &str, group: u32| SearchPath { id: id.into(), path: path.into(), key: String::new(), kind: Kind::Folder, group };
    let paths =
        [folder(r"C:\a\", "GAME", 3), folder(r"C:\b\", "GAME", 3), folder(r"C:\c\", "MOD", 3), folder(r"C:\d\", "GAME", 0), folder(r"C:\e\", "GAME", 4)];
    let order = mount_order(&paths, |dir| match dir {
        r"C:\a\" => vec!["pak01_dir.vpk".into()],
        r"C:\b\" => vec!["PAK01_DIR.VPK".into(), "pak02_dir.vpk".into()],
        _ => vec!["pak01_dir.vpk".into(), "pak02_dir.vpk".into()],
    });
    let paks: Vec<&str> = order.iter().filter(|p| matches!(p.kind, Kind::Pak(_))).map(|p| p.path.as_str()).collect();
    // `b` shares group 3 and the ID with `a`, which has pak01; `c` has another ID, `d` no group, `e` another group.
    assert_eq!(
        paks,
        [
            r"C:\a\pak01.vpk",
            r"C:\b\pak02.vpk",
            r"C:\c\pak01.vpk",
            r"C:\c\pak02.vpk",
            r"C:\d\pak01.vpk",
            r"C:\d\pak02.vpk",
            r"C:\e\pak01.vpk",
            r"C:\e\pak02.vpk"
        ]
    );
    // Gameinfo paths are never grouped.
    let p = search_paths(GAMEINFO.as_bytes(), None, Path::new(GAME), &Settings::default()).unwrap();
    assert!(p.iter().all(|p| p.group == 0));
}
