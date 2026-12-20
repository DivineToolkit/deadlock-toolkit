//! The installed game's two `gameinfo.gi` files: what they mount, in order.
//!
//! cargo test -p dl-game --test installed -- --ignored --nocapture

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use std::path::PathBuf;

use dl_game::gameinfo::{engine_path, mount_order_on_disk, reads_as_game, search_paths, Kind, Settings};
use dl_game::GameInstall;

fn install() -> Option<GameInstall> {
    match std::env::var_os("DEADLOCK_GAME_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => {
            let dir = PathBuf::from(dir);
            Some(GameInstall::at(&dir).or_else(|_| GameInstall::in_steam(&dir)).unwrap())
        }
        None => GameInstall::discover().ok(),
    }
}

#[test]
#[ignore = "reads the installed game"]
fn both_gameinfo_files() {
    let Some(g) = install() else {
        eprintln!("skipped: no Deadlock install (set DEADLOCK_GAME_DIR)");
        return;
    };
    let game = g.root().join("game");
    for (name, file, branch) in
        [("citadel", g.gameinfo(), Some(g.citadel_dir().join("gameinfo_branchspecific.gi"))), ("core", g.core_dir().join("gameinfo.gi"), None)]
    {
        let bytes = std::fs::read(&file).unwrap();
        let doc = s2_kv1::Document::parse_with(&bytes, s2_kv1::Options::default().with_escapes(false)).unwrap();
        assert_eq!(doc.to_bytes(), bytes, "{name}: write back");
        let branch = branch.and_then(|b| std::fs::read(b).ok());
        let paths = search_paths(&bytes, branch.as_deref(), &game, &Settings::default()).unwrap();
        let order = mount_order_on_disk(&paths);
        println!("{name}: {} search paths, {} after the pak scan", paths.len(), order.len());
        for p in &order {
            println!("  {:<18} {:<8} {}", p.id, format!("{:?}", p.kind), p.path);
        }
        let base = engine_path(&game, "");
        let ids: Vec<_> = paths.iter().filter(|p| p.id == "GAME").map(|p| p.path.strip_prefix(&base).unwrap_or(&p.path).to_owned()).collect();
        if name == "citadel" {
            assert_eq!(ids, [r"citadel\addons\", r"citadel\", r"core\"]);
            assert!(reads_as_game(&paths, &g.addons_dir()));
            assert!(g.reads_addons(&Settings::default()).unwrap());
            let german = search_paths(&bytes, branch.as_deref(), &game, &Settings::default().with_language("german")).unwrap();
            assert_eq!(german[0].path, format!(r"{base}citadel_german\"));
            // The game's own pak01 comes after every addon pak, and before every loose folder.
            let game_pak = order.iter().position(|p| p.id == "GAME" && p.path.ends_with(r"\citadel\pak01.vpk")).unwrap();
            assert!(order[..game_pak].iter().all(|p| p.id != "GAME" || p.path.contains(r"\addons\")));
            let first_folder = order.iter().position(|p| p.kind == Kind::Folder).unwrap();
            assert!(game_pak < first_folder && order[first_folder..].iter().all(|p| p.kind == Kind::Folder));
        } else {
            assert_eq!(ids, [r"core\"]);
        }
    }
}
