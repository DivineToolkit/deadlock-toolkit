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
