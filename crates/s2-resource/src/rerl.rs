//! `RERL`: the list of resources a file names, each with the id the game gives that name.

use std::borrow::Cow;

use crate::{ResourceError, Result};

/// One entry: a resource name as stored (lowercase, uncompiled: `materials/x.vtex`) and its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtRef {
    pub id: u64,
    pub name: String,
}

impl ExtRef {
    /// An entry for `name`, normalised the way the game does, with its id.
    pub fn named(name: &str) -> Self {
        let name = normalize(name);
        Self { id: murmur64b(name.as_bytes(), SEED), name }
    }
}

const SEED: u64 = 0xEDAB_CDEF;
const ENTRY_LEN: usize = 16;

// The engine's name rules: ASCII lowercase, `\` to `/`, runs of `/` collapsed, `./` segments removed.
fn normalize(name: &str) -> String {
    let mut slashed = String::with_capacity(name.len());
    for c in name.to_ascii_lowercase().chars().map(|c| if c == '\\' { '/' } else { c }) {
        if c != '/' || !slashed.ends_with('/') {
            slashed.push(c);
        }
    }
    let parts: Vec<&str> = slashed.split('/').collect();
    let last = parts.len() - 1;
    let kept: Vec<&str> = parts.iter().enumerate().filter(|&(i, &p)| p != "." || i == last).map(|(_, &p)| p).collect();
    kept.join("/")
}

/// The id the game gives a resource name: MurmurHash64B over the name, lowercase with `/`.
/// The stored names carry no `_c`.
pub fn resource_id(name: &str) -> u64 {
    murmur64b(normalize(name).as_bytes(), SEED)
}

// MurmurHash64B, from the public-domain reference.
fn murmur64b(data: &[u8], seed: u64) -> u64 {
    const M: u32 = 0x5bd1_e995;
    let mix = |k: u32| {
        let k = k.wrapping_mul(M);
        (k ^ (k >> 24)).wrapping_mul(M)
    };
    let word = |c: &[u8]| u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
    let mut h1 = (seed as u32) ^ data.len() as u32;
    let mut h2 = (seed >> 32) as u32;
    let mut rest = data;
    while rest.len() >= 8 {
        h1 = h1.wrapping_mul(M) ^ mix(word(&rest[..4]));
        h2 = h2.wrapping_mul(M) ^ mix(word(&rest[4..8]));
        rest = &rest[8..];
    }
    if rest.len() >= 4 {
        h1 = h1.wrapping_mul(M) ^ mix(word(&rest[..4]));
        rest = &rest[4..];
    }
    if !rest.is_empty() {
        for (i, &b) in rest.iter().enumerate() {
            h2 ^= u32::from(b) << (8 * i);
        }
        h2 = h2.wrapping_mul(M);
    }
    h1 = (h1 ^ (h2 >> 18)).wrapping_mul(M);
    h2 = (h2 ^ (h1 >> 22)).wrapping_mul(M);
    h1 = (h1 ^ (h2 >> 17)).wrapping_mul(M);
    h2 = (h2 ^ (h1 >> 19)).wrapping_mul(M);
    (u64::from(h1) << 32) | u64::from(h2)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// The entries of a RERL block, in stored order.
pub fn read(block: &[u8]) -> Result<Vec<ExtRef>> {
    let (offset, count) = (u32_at(block, 0).unwrap_or(0), u32_at(block, 4).unwrap_or(0));
    let table_end = u64::from(offset) + u64::from(count) * ENTRY_LEN as u64;
    if block.len() < 8 || offset < 8 || table_end > block.len() as u64 {
        return Err(ResourceError::RerlTable { offset, count, len: block.len() });
    }
    let mut refs = Vec::with_capacity(count as usize);
    for index in 0..count as usize {
        let entry = offset as usize + ENTRY_LEN * index;
        let bad = |reason| ResourceError::RerlName { index, reason };
        let (Some(id), Some(rel)) = (u64_at(block, entry), u64_at(block, entry + 8)) else {
            return Err(bad("entry outside the block"));
        };
        // The name offset counts from its own field.
        let at = (entry as i64 + 8).checked_add(rel as i64).and_then(|at| usize::try_from(at).ok());
        let rest = at.and_then(|at| block.get(at..)).ok_or(bad("name outside the block"))?;
        let end = rest.iter().position(|&b| b == 0).ok_or(bad("name has no end"))?;
        let name = std::str::from_utf8(&rest[..end]).map_err(|_| bad("name is not UTF-8"))?;
        refs.push(ExtRef { id, name: name.to_owned() });
    }
    Ok(refs)
}

/// A RERL block with these entries in this order (Valve sorts them by name).
/// The entries start at 8; the writer moves them to 12 where the block starts off an 8-byte boundary.
pub fn write(refs: &[ExtRef]) -> Vec<u8> {
    let mut out = vec![0; 8 + ENTRY_LEN * refs.len()];
    out[..4].copy_from_slice(&8u32.to_le_bytes());
    out[4..8].copy_from_slice(&(refs.len() as u32).to_le_bytes());
    for (i, r) in refs.iter().enumerate() {
        let entry = 8 + ENTRY_LEN * i;
        let rel = (out.len() - (entry + 8)) as u64;
        out[entry..entry + 8].copy_from_slice(&r.id.to_le_bytes());
        out[entry + 8..entry + 16].copy_from_slice(&rel.to_le_bytes());
        out.extend_from_slice(r.name.as_bytes());
        out.push(0);
    }
    out
}

/// Point the list from `old` at `new`. `old` stays listed when the file still names it; the list
/// ends sorted by name.
pub fn repoint(refs: &mut Vec<ExtRef>, old: &str, new: &str, old_still_named: bool) {
    let (old, new) = (normalize(old), normalize(new));
    if old == new {
        return;
    }
    let old_at = refs.iter().position(|r| normalize(&r.name) == old);
    let has_new = refs.iter().any(|r| normalize(&r.name) == new);
    match (old_at, has_new, old_still_named) {
        (Some(i), false, false) => refs[i] = ExtRef::named(&new),
        (Some(i), true, false) => {
            refs.remove(i);
        }
        (_, false, _) => refs.push(ExtRef::named(&new)),
        (_, true, _) => {}
    }
    refs.sort_by(|a, b| a.name.cmp(&b.name));
}

/// The block as Valve stores it at file offset `at`: its entry table on an 8-byte boundary.
pub(crate) fn place(block: &[u8], at: usize) -> Cow<'_, [u8]> {
    let want: u32 = if at.is_multiple_of(8) { 8 } else { 12 };
    let now = u32_at(block, 0);
    let movable = match now {
        Some(8) => block.len() >= 8,
        Some(12) => block.get(8..12) == Some(&[0; 4]),
        _ => false,
    };
    match now {
        Some(now) if movable && now != want => {
            let mut out = Vec::with_capacity(block.len() + 4);
            out.extend_from_slice(&want.to_le_bytes());
            out.extend_from_slice(&block[4..8]);
            out.resize(want as usize, 0);
            out.extend_from_slice(&block[now as usize..]);
            Cow::Owned(out)
        }
        _ => Cow::Borrowed(block),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::valve_rerl;

    #[test]
    fn ids_match_the_game() {
        // From a RERL in the game's core pak01, build 27334807.
        assert_eq!(resource_id("panorama/images/collapse_tga.vtex"), 0x96cf_a58c_cd21_d914);
        assert_eq!(resource_id("Panorama\\Images\\Collapse_TGA.vtex"), 0x96cf_a58c_cd21_d914);
        assert_eq!(resource_id("a.vmat"), 0xe2c9_38c2_debb_d292);
        assert_eq!(ExtRef::named("A\\B.vmat"), ExtRef { id: resource_id("a/b.vmat"), name: "a/b.vmat".into() });
    }

    #[test]
    fn reads_entries_at_8_or_12() {
        let refs = read(valve_rerl()).unwrap();
        assert_eq!(refs, [ExtRef::named("a.vmat")]);
        assert_eq!(read(&write(&refs)).unwrap(), refs);
    }

    #[test]
    fn entries_move_to_an_8_byte_file_boundary() {
        let at12 = valve_rerl();
        let at8 = write(&read(at12).unwrap());
        assert_eq!(place(&at8, 52), at12);
        assert_eq!(place(at12, 64), at8.as_slice());
        assert_eq!(place(at12, 52), at12);
    }

    #[test]
    fn odd_blocks_are_left_in_place() {
        for b in [&b"\x10\0\0\0\0\0\0\0"[..], b"\x0c\0\0\0\0\0\0\0\x01\0\0\0", b"\x08\0"] {
            assert_eq!(place(b, 52), b);
        }
    }

    #[test]
    fn empty_list() {
        assert_eq!(write(&[]), [8, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(read(&write(&[])).unwrap(), []);
    }

    #[test]
    fn bad_blocks_are_errors() {
        assert!(matches!(read(b"\x08\0\0"), Err(ResourceError::RerlTable { .. })));
        assert!(matches!(read(b"\x08\0\0\0\xff\xff\xff\x7f"), Err(ResourceError::RerlTable { count: 0x7FFF_FFFF, len: 8, .. })));
        let mut b = write(&[ExtRef::named("x")]);
        b[16..24].copy_from_slice(&(-100i64).to_le_bytes());
        assert!(matches!(read(&b), Err(ResourceError::RerlName { index: 0, reason: "name outside the block" })));
        b[16..24].copy_from_slice(&i64::MAX.to_le_bytes());
        assert!(matches!(read(&b), Err(ResourceError::RerlName { index: 0, .. })));
        let mut b = write(&[ExtRef::named("x")]);
        b.pop();
        assert!(matches!(read(&b), Err(ResourceError::RerlName { index: 0, reason: "name has no end" })));
        let mut b = write(&[ExtRef::named("x")]);
        b[24] = 0xFF;
        assert!(matches!(read(&b), Err(ResourceError::RerlName { index: 0, reason: "name is not UTF-8" })));
    }

    fn names(refs: &[ExtRef]) -> Vec<&str> {
        refs.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn repoint_follows_what_the_file_still_names() {
        let list = || vec![ExtRef::named("b.vnmclip"), ExtRef::named("d.vnmclip")];
        let mut r = list();
        repoint(&mut r, "d.vnmclip", "a.vnmclip", false);
        assert_eq!(names(&r), ["a.vnmclip", "b.vnmclip"]);
        assert_eq!(r[0].id, resource_id("a.vnmclip"));
        let mut r = list();
        repoint(&mut r, "D.vnmclip", "b.vnmclip", false);
        assert_eq!(names(&r), ["b.vnmclip"]);
        let mut r = list();
        repoint(&mut r, "d.vnmclip", "c.vnmclip", true);
        assert_eq!(names(&r), ["b.vnmclip", "c.vnmclip", "d.vnmclip"]);
        let mut r = list();
        repoint(&mut r, "d.vnmclip", "b.vnmclip", true);
        assert_eq!(names(&r), ["b.vnmclip", "d.vnmclip"]);
        let mut r = list();
        repoint(&mut r, "x.vnmclip", "c.vnmclip", false);
        assert_eq!(names(&r), ["b.vnmclip", "c.vnmclip", "d.vnmclip"]);
    }

    #[test]
    fn normalising_follows_the_engine() {
        let id = resource_id("a/b.vmat");
        for name in ["a//b.vmat", "./a/b.vmat", "a/./b.vmat", "A\\\\B.VMAT", "A\\B.VMAT", ".\\a\\.\\b.vmat", "././a///./b.vmat"] {
            assert_eq!(resource_id(name), id, "{name}");
            assert_eq!(ExtRef::named(name), ExtRef { id, name: "a/b.vmat".into() }, "{name}");
        }
        assert_eq!(normalize("a/b.vmat"), "a/b.vmat");
        assert_eq!(normalize("\u{c9}A.vmat"), "\u{c9}a.vmat");
    }

    #[test]
    fn an_entry_table_inside_the_header_is_an_error() {
        let mut b = vec![0, 0, 0, 0, 1, 0, 0, 0];
        b.extend_from_slice(&[0; 16]);
        assert!(matches!(read(&b), Err(ResourceError::RerlTable { offset: 0, count: 1, .. })));
        b[0] = 4;
        assert!(matches!(read(&b), Err(ResourceError::RerlTable { offset: 4, .. })));
        b[0] = 7;
        assert!(matches!(read(&b), Err(ResourceError::RerlTable { offset: 7, .. })));
    }

    #[test]
    fn hand_written_blocks_read_with_the_table_at_8_or_12() {
        let want = [ExtRef { id: 0xe2c9_38c2_debb_d292, name: "a.vmat".into() }];
        let at8: &[u8] = b"\x08\0\0\0\x01\0\0\0\x92\xd2\xbb\xde\xc2\x38\xc9\xe2\x08\0\0\0\0\0\0\0a.vmat\0";
        let at12: &[u8] = b"\x0c\0\0\0\x01\0\0\0\0\0\0\0\x92\xd2\xbb\xde\xc2\x38\xc9\xe2\x08\0\0\0\0\0\0\0a.vmat\0";
        assert_eq!(read(at8).unwrap(), want);
        assert_eq!(read(at12).unwrap(), want);
    }

    #[test]
    fn repoint_to_the_same_resource_changes_nothing() {
        for new in ["a.vnmclip", "A.vnmclip", "./a.vnmclip", ".\\a.vnmclip"] {
            for still in [false, true] {
                let mut r = vec![ExtRef::named("a.vnmclip"), ExtRef::named("b.vnmclip")];
                let before = r.clone();
                repoint(&mut r, "a.vnmclip", new, still);
                assert_eq!(r, before, "{new} {still}");
            }
        }
        let mut r = vec![ExtRef::named("x/a.vnmclip")];
        repoint(&mut r, "x/a.vnmclip", "X\\A.vnmclip", false);
        assert_eq!(r, [ExtRef::named("x/a.vnmclip")]);
    }

    #[test]
    fn repoint_compares_normalised_names() {
        let mut r = vec![ExtRef::named("a/b.vmat")];
        repoint(&mut r, "x.vmat", "a\\b.vmat", true);
        assert_eq!(names(&r), ["a/b.vmat"]);
        let mut r = vec![ExtRef::named("a/b.vmat"), ExtRef::named("c.vmat")];
        repoint(&mut r, "A\\B.vmat", "d.vmat", false);
        assert_eq!(names(&r), ["c.vmat", "d.vmat"]);
        let mut r = vec![ExtRef::named("a/b.vmat"), ExtRef::named("c.vmat")];
        repoint(&mut r, "./a//b.VMAT", "C.vmat", false);
        assert_eq!(names(&r), ["c.vmat"]);
    }
}
