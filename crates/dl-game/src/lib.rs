//! The Deadlock install: where it is, its folders, its build, its addon slots.

use std::path::{Path, PathBuf};

pub mod addons;
pub mod gameinfo;
mod kv;

use kv::Kv;

/// Deadlock's Steam app id.
pub const APP_ID: u32 = 1422450;

const MANIFEST: &str = "appmanifest_1422450.acf";

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GameError {
    #[error("Deadlock was not found on this computer")]
    NotFound,
    #[error("{0}: not a Deadlock install (no game/citadel/pak01_dir.vpk)")]
    NotAnInstall(PathBuf),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("addon slot {0} is outside 1..=99")]
    BadSlot(u8),
    #[error("{0:?} is not an addon name (pak01_dir.vpk to pak99_dir.vpk)")]
    BadSlotName(String),
    #[error(transparent)]
    GameInfo(#[from] gameinfo::GameInfoError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameInstall {
    root: PathBuf,
}

impl GameInstall {
    /// Steam's install folders from the registry, then the usual folders; first one with the game wins.
    pub fn discover() -> Result<Self, GameError> {
        let mut roots = registry_roots();
        roots.extend(fallback_roots());
        roots.iter().find_map(|r| Self::in_steam(r).ok()).ok_or(GameError::NotFound)
    }

    /// The install in any library of the Steam folder `steam` (its `libraryfolders.vdf`).
    pub fn in_steam(steam: &Path) -> Result<Self, GameError> {
        let mut libraries = vec![steam.to_path_buf()];
        if let Ok(text) = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")) {
            libraries.extend(library_paths(&kv::parse(&text)));
        }
        libraries
            .iter()
            .find_map(|lib| {
                let apps = lib.join("steamapps");
                let dir = read_kv(&apps.join(MANIFEST))
                    .and_then(|m| m.get("AppState")?.get("installdir")?.as_str().map(str::to_owned))
                    .unwrap_or_else(|| "Deadlock".to_owned());
                Self::at(apps.join("common").join(dir)).ok()
            })
            .ok_or(GameError::NotFound)
    }

    /// An install at `root` (the folder holding `game/`).
    pub fn at(root: impl Into<PathBuf>) -> Result<Self, GameError> {
        let root = root.into();
        if root.join("game").join("citadel").join("pak01_dir.vpk").is_file() {
            Ok(Self { root })
        } else {
            Err(GameError::NotAnInstall(root))
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn citadel_dir(&self) -> PathBuf {
        self.root.join("game").join("citadel")
    }

    pub fn core_dir(&self) -> PathBuf {
        self.root.join("game").join("core")
    }

    pub fn game_vpk(&self) -> PathBuf {
        self.citadel_dir().join("pak01_dir.vpk")
    }

    pub fn core_vpk(&self) -> PathBuf {
        self.core_dir().join("pak01_dir.vpk")
    }

    pub fn addons_dir(&self) -> PathBuf {
        self.citadel_dir().join("addons")
    }

    /// `game/citadel/gameinfo.gi`.
    pub fn gameinfo(&self) -> PathBuf {
        self.citadel_dir().join("gameinfo.gi")
    }

    /// The search paths the game mounts from its `gameinfo.gi` and `gameinfo_branchspecific.gi`, in the order
    /// they are added, without the paks in them ([`gameinfo::mount_order`]).
    pub fn search_paths(&self, settings: &gameinfo::Settings) -> Result<Vec<gameinfo::SearchPath>, GameError> {
        let main = std::fs::read(self.gameinfo())?;
        let branch = match std::fs::read(self.citadel_dir().join("gameinfo_branchspecific.gi")) {
            Ok(b) if !b.is_empty() => Some(b),
            Ok(_) => None,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        Ok(gameinfo::search_paths(&main, branch.as_deref(), &self.root.join("game"), settings)?)
    }

    /// Whether the game reads `citadel/addons`: a `Game` search path names it.
    pub fn reads_addons(&self, settings: &gameinfo::Settings) -> Result<bool, GameError> {
        Ok(gameinfo::reads_as_game(&self.search_paths(settings)?, &self.addons_dir()))
    }

    /// Steam's build id, from the app manifest next to `common/`.
    pub fn build_id(&self) -> Option<u64> {
        let apps = self.root.parent()?.parent()?;
        read_kv(&apps.join(MANIFEST))?.get("AppState")?.get("buildid")?.as_str()?.parse().ok()
    }

    /// `ClientVersion` from `citadel/steam.inf`.
    pub fn client_version(&self) -> Option<u32> {
        let text = std::fs::read_to_string(self.citadel_dir().join("steam.inf")).ok()?;
        text.lines().find_map(|l| l.trim().strip_prefix("ClientVersion=")?.trim().parse().ok())
    }
}

/// The game's `pak01_dir.vpk` above an opened VPK, else the discovered install's. Never `opened` itself.
pub fn guess_game_vpk(opened: &Path) -> Option<PathBuf> {
    let same = |p: &Path| match (p.canonicalize(), opened.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => p == opened,
    };
    let near = opened.ancestors().skip(1).flat_map(|d| [d.join("pak01_dir.vpk"), d.join("game").join("citadel").join("pak01_dir.vpk")]);
    let installed = std::iter::once_with(|| GameInstall::discover().ok().map(|g| g.game_vpk())).flatten();
    // A pak01 inside an `addons` folder is a mod, not the game.
    let in_addons = |p: &Path| p.parent().and_then(Path::file_name).is_some_and(|n| n.eq_ignore_ascii_case("addons"));
    near.chain(installed).find(|p| p.is_file() && !in_addons(p) && !same(p))
}

fn read_kv(path: &Path) -> Option<Kv> {
    std::fs::read_to_string(path).ok().map(|t| kv::parse(&t))
}

// Both layouts: `"1" { "path" "D:\\SteamLibrary" ... }` and the older `"1" "D:\\SteamLibrary"`.
fn library_paths(file: &Kv) -> Vec<PathBuf> {
    let Some(list) = file.get("libraryfolders") else { return Vec::new() };
    list.pairs()
        .iter()
        .filter(|(k, _)| k.parse::<u32>().is_ok())
        .filter_map(|(_, v)| match v {
            Kv::Str(p) => Some(PathBuf::from(p)),
            Kv::Block(_) => v.get("path")?.as_str().map(PathBuf::from),
        })
        .filter(|p| !p.as_os_str().is_empty())
        .collect()
}

#[cfg(windows)]
fn registry_roots() -> Vec<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;
    let read = |hive, key: &str, value: &str| RegKey::predef(hive).open_subkey(key).and_then(|k| k.get_value::<String, _>(value)).ok();
    [read(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"), read(HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath")]
        .into_iter()
        .flatten()
        .map(PathBuf::from)
        .collect()
}

#[cfg(not(windows))]
fn registry_roots() -> Vec<PathBuf> {
    Vec::new()
}

// Last resort: where Steam usually is.
fn fallback_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(v) = std::env::var_os(var) {
            roots.push(PathBuf::from(v).join("Steam"));
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let h = PathBuf::from(home);
        roots.push(h.join(".steam").join("steam"));
        roots.push(h.join(".local").join("share").join("Steam"));
    }
    for drive in ["C", "D", "E", "F"] {
        roots.push(PathBuf::from(format!("{drive}:\\Steam")));
        roots.push(PathBuf::from(format!("{drive}:\\SteamLibrary")));
        roots.push(PathBuf::from(format!("{drive}:\\Program Files (x86)\\Steam")));
    }
    roots
}
#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dl-game-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }

    // A fake install: `<root>/game/citadel/pak01_dir.vpk`.
    fn install(root: &Path) {
        touch(&root.join("game/citadel/pak01_dir.vpk"));
    }

    #[test]
    fn at_checks_for_the_game_vpk() {
        let root = tmp_dir("at");
        assert!(matches!(GameInstall::at(&root), Err(GameError::NotAnInstall(_))));
        install(&root);
        let g = GameInstall::at(&root).unwrap();
        assert_eq!(g.root(), root.as_path());
        assert_eq!(g.game_vpk(), root.join("game").join("citadel").join("pak01_dir.vpk"));
        assert_eq!(g.core_vpk(), root.join("game").join("core").join("pak01_dir.vpk"));
        assert_eq!(g.addons_dir(), root.join("game").join("citadel").join("addons"));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn finds_the_game_in_another_library() {
        let steam = tmp_dir("steam");
        let lib = tmp_dir("lib");
        let vdf = format!(
            "\"libraryfolders\"\n{{\n\t\"0\" {{ \"path\" \"{}\" }}\n\t\"1\" {{ \"path\" \"{}\" \"apps\" {{ \"1422450\" \"1\" }} }}\n}}\n",
            steam.display().to_string().replace('\\', "\\\\"),
            lib.display().to_string().replace('\\', "\\\\")
        );
        touch(&steam.join("steamapps/libraryfolders.vdf"));
        std::fs::write(steam.join("steamapps/libraryfolders.vdf"), vdf).unwrap();
        install(&lib.join("steamapps/common/Deadlock"));
        std::fs::write(lib.join("steamapps").join(MANIFEST), "\"AppState\" { \"appid\" \"1422450\" \"installdir\" \"Deadlock\" \"buildid\" \"27334807\" }")
            .unwrap();
        let g = GameInstall::in_steam(&steam).unwrap();
        assert_eq!(g.root(), lib.join("steamapps").join("common").join("Deadlock").as_path());
        assert_eq!(g.build_id(), Some(27334807));
        std::fs::remove_dir_all(steam).ok();
        std::fs::remove_dir_all(lib).ok();
    }

    #[test]
    fn old_library_list_and_missing_game() {
        let steam = tmp_dir("old");
        touch(&steam.join("steamapps/libraryfolders.vdf"));
        std::fs::write(steam.join("steamapps/libraryfolders.vdf"), "\"LibraryFolders\" { \"TimeNextStatsReport\" \"1\" \"1\" \"Z:\\\\nowhere\" }").unwrap();
        assert_eq!(
            library_paths(&kv::parse(&std::fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")).unwrap())),
            vec![PathBuf::from("Z:\\nowhere")]
        );
        assert!(matches!(GameInstall::in_steam(&steam), Err(GameError::NotFound)));
        install(&steam.join("steamapps/common/Deadlock"));
        assert!(GameInstall::in_steam(&steam).unwrap().build_id().is_none());
        std::fs::remove_dir_all(steam).ok();
    }

    #[test]
    fn client_version_comes_from_steam_inf() {
        let root = tmp_dir("inf");
        install(&root);
        std::fs::write(root.join("game/citadel/steam.inf"), "ClientVersion=6913\r\nServerVersion=6913\r\n").unwrap();
        assert_eq!(GameInstall::at(&root).unwrap().client_version(), Some(6913));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn guess_skips_addon_paks_and_finds_the_game() {
        let root = tmp_dir("guess");
        let game = root.join("game/citadel/pak01_dir.vpk");
        let addon1 = root.join("game/citadel/addons/pak01_dir.vpk");
        let addon2 = root.join("game/citadel/addons/pak02_dir.vpk");
        for p in [&game, &addon1, &addon2] {
            touch(p);
        }
        assert_eq!(guess_game_vpk(&addon2), Some(game.clone()));
        assert_eq!(guess_game_vpk(&addon1), Some(game));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn guess_ignores_an_addons_folder_in_any_case() {
        let root = tmp_dir("guess-case");
        let game = root.join("game/citadel/pak01_dir.vpk");
        touch(&game);
        touch(&root.join("game/citadel/Addons/pak01_dir.vpk"));
        let opened = root.join("game/citadel/Addons/pak03_dir.vpk");
        touch(&opened);
        assert_eq!(guess_game_vpk(&opened), Some(game));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn empty_library_paths_are_skipped() {
        let kv = kv::parse("\"libraryfolders\" { \"0\" { \"path\" \"\" } \"1\" \"\" \"2\" { \"path\" \"D:\\\\Lib\" } }");
        assert_eq!(library_paths(&kv), vec![PathBuf::from("D:\\Lib")]);
    }

    #[test]
    fn addons_follow_the_gameinfo() {
        let root = tmp_dir("gi");
        install(&root);
        let gi = root.join("game/citadel/gameinfo.gi");
        std::fs::write(&gi, "\"GameInfo\" { FileSystem { SearchPaths { Game citadel/addons Game citadel } } }").unwrap();
        let g = GameInstall::at(&root).unwrap();
        let s = gameinfo::Settings::default();
        assert!(g.reads_addons(&s).unwrap());
        std::fs::write(&gi, "\"GameInfo\" { FileSystem { SearchPaths { Game citadel } } }").unwrap();
        assert!(!g.reads_addons(&s).unwrap());
        std::fs::write(root.join("game/citadel/gameinfo_branchspecific.gi"), "\"GameInfo\" { FileSystem { SearchPaths { Game citadel\\addons } } }").unwrap();
        assert!(g.reads_addons(&s).unwrap());
        std::fs::write(&gi, "\"GameInfo\" {").unwrap();
        assert!(matches!(g.reads_addons(&s), Err(GameError::GameInfo(_))));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    #[ignore = "reads the installed game"]
    fn discovers_this_machines_install() {
        let Ok(g) = GameInstall::discover() else {
            eprintln!("skipped: no Deadlock install");
            return;
        };
        assert!(g.game_vpk().is_file());
        println!("{} build {:?} client {:?}", g.root().display(), g.build_id(), g.client_version());
    }
}
