//! `citadel/addons`: the engine mounts only `pak01_dir.vpk` .. `pak99_dir.vpk`.

use std::path::Path;

use crate::GameError;

/// `7` -> `pak07_dir.vpk`.
pub fn slot_name(n: u8) -> Result<String, GameError> {
    if (1..=99).contains(&n) {
        Ok(format!("pak{n:02}_dir.vpk"))
    } else {
        Err(GameError::BadSlot(n))
    }
}

/// The slot of a file name the engine mounts: exactly 13 characters, `pak`, two digits, `_dir.vpk`, not 00.
pub fn parse_slot(file_name: &str) -> Option<u8> {
    let b = file_name.as_bytes();
    if b.len() != 13 || !b[..3].eq_ignore_ascii_case(b"pak") || !b[5..].eq_ignore_ascii_case(b"_dir.vpk") {
        return None;
    }
    let (hi, lo) = (b[3], b[4]);
    if !hi.is_ascii_digit() || !lo.is_ascii_digit() {
        return None;
    }
    let n = (hi - b'0') * 10 + (lo - b'0');
    (n != 0).then_some(n)
}

/// Slots taken in `dir`, ascending.
pub fn used_slots(dir: &Path) -> std::io::Result<Vec<u8>> {
    let mut used = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        if let Some(n) = parse_slot(&entry?.file_name().to_string_lossy()) {
            used.push(n);
        }
    }
    used.sort_unstable();
    used.dedup();
    Ok(used)
}

pub fn first_free_slot(dir: &Path) -> std::io::Result<Option<u8>> {
    let used = used_slots(dir)?;
    Ok((1..=99).find(|n| used.binary_search(n).is_err()))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_slots() {
        assert_eq!(slot_name(1).unwrap(), "pak01_dir.vpk");
        assert_eq!(slot_name(99).unwrap(), "pak99_dir.vpk");
        assert!(matches!(slot_name(0), Err(GameError::BadSlot(0))));
        assert!(matches!(slot_name(100), Err(GameError::BadSlot(100))));
        assert_eq!(parse_slot("pak07_dir.vpk"), Some(7));
        assert_eq!(parse_slot("PAK42_DIR.VPK"), Some(42));
        for bad in
            ["pak00_dir.vpk", "pak3_dir.vpk", "pak100_dir.vpk", "pak01_000.vpk", "pak0a_dir.vpk", "pak02_dir.vpk.wiz-disabled", "local-0e02_pak07_dir.vpk"]
        {
            assert_eq!(parse_slot(bad), None, "{bad}");
        }
    }

    #[test]
    fn used_and_free_slots_in_a_folder() {
        let dir = std::env::temp_dir().join(format!("dl-game-addons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["pak01_dir.vpk", "pak01_000.vpk", "pak03_dir.vpk", "pak02_dir.vpk.bak", "readme.txt"] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        assert_eq!(used_slots(&dir).unwrap(), vec![1, 3]);
        assert_eq!(first_free_slot(&dir).unwrap(), Some(2));
        for n in 1..=99 {
            std::fs::write(dir.join(slot_name(n).unwrap()), b"x").unwrap();
        }
        assert_eq!(first_free_slot(&dir).unwrap(), None);
        assert!(used_slots(&dir.join("missing")).is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
