//! Two addons that replace one hero card with different pictures, to see which slot wins.
//!
//!   cargo run -p s2-vpk --example conflict_addons -- install
//!   cargo run -p s2-vpk --example conflict_addons -- remove <first> <second>

use std::path::Path;

use s2_vpk::{VpkArchive, VpkWriter};

const TARGET: &str = "panorama/images/heroes/inferno_card_psd.vtex_c";
const FIRST: &str = "panorama/images/heroes/haze_card_psd.vtex_c";
const SECOND: &str = "panorama/images/heroes/bebop_card_psd.vtex_c";

type Fail = Box<dyn std::error::Error>;

fn main() -> Result<(), Fail> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: conflict_addons install | remove <first> <second>";
    match args.first().map(String::as_str) {
        Some("install") => install(),
        Some("remove") if args.len() > 1 => remove(&args[1..]),
        _ => Err(usage.into()),
    }
}

fn install() -> Result<(), Fail> {
    let game_dir = dl_game::GameInstall::discover()?;
    let addons = game_dir.addons_dir();
    // An installed addon that already replaces the card would hide the answer.
    for entry in std::fs::read_dir(&addons)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if dl_game::addons::parse_slot(&name).is_some() && holds_target(&entry.path()) {
            return Err(format!("{name} already replaces {TARGET}: disable it first").into());
        }
    }
    let game = VpkArchive::open(game_dir.game_vpk())?;
    let mut donors = Vec::new();
    for donor in [FIRST, SECOND] {
        donors.push(game.read(game.get(donor).ok_or("donor card missing from pak01")?)?);
    }
    for (bytes, label) in donors.iter().zip(["Haze", "Bebop"]) {
        let slot = dl_game::addons::first_free_slot(&addons)?.ok_or("no free addon slot")?;
        let name = dl_game::addons::slot_name(slot)?;
        let mut w = VpkWriter::create(addons.join(&name))?;
        w.add(TARGET, bytes)?;
        w.finish()?;
        println!("{name}: Infernus card shows {label}");
    }
    Ok(())
}

fn remove(names: &[String]) -> Result<(), Fail> {
    let addons = dl_game::GameInstall::discover()?.addons_dir();
    // Check every name before deleting anything.
    for name in names {
        if dl_game::addons::parse_slot(name).is_none() || !is_test_addon(&addons.join(name)) {
            return Err(format!("{name} is not a test addon, nothing removed").into());
        }
    }
    for name in names {
        std::fs::remove_file(addons.join(name))?;
        println!("removed {name}");
    }
    Ok(())
}

fn holds_target(path: &Path) -> bool {
    VpkArchive::open(path).is_ok_and(|v| v.get(TARGET).is_some())
}

/// Only an archive holding exactly the test file is ever deleted.
fn is_test_addon(path: &Path) -> bool {
    VpkArchive::open(path).is_ok_and(|v| v.entries().len() == 1 && v.get(TARGET).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(dir: &Path, name: &str, files: &[&str]) -> std::path::PathBuf {
        let path = dir.join(name);
        let mut w = VpkWriter::create(&path).unwrap();
        for f in files {
            w.add(f, b"data").unwrap();
        }
        w.finish().unwrap();
        path
    }

    #[test]
    fn only_a_lone_target_entry_is_ours() {
        let dir = tempfile::tempdir().unwrap();
        let ours = make(dir.path(), "pak01_dir.vpk", &[TARGET]);
        let plus = make(dir.path(), "pak02_dir.vpk", &[TARGET, FIRST]);
        let other = make(dir.path(), "pak03_dir.vpk", &[FIRST]);
        let broken = dir.path().join("pak04_dir.vpk");
        std::fs::write(&broken, b"not a vpk").unwrap();
        assert!(is_test_addon(&ours));
        assert!(!is_test_addon(&plus));
        assert!(!is_test_addon(&other));
        assert!(!is_test_addon(&broken));
        assert!(!is_test_addon(&dir.path().join("missing_dir.vpk")));
    }

    #[test]
    fn holds_target_finds_it_among_others() {
        let dir = tempfile::tempdir().unwrap();
        assert!(holds_target(&make(dir.path(), "pak01_dir.vpk", &[TARGET, FIRST])));
        assert!(!holds_target(&make(dir.path(), "pak02_dir.vpk", &[FIRST])));
    }
}
