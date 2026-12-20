//! `gameinfo.gi`: the search paths the engine mounts, in its order.
//!
//! The engine reads the file as KeyValues without escapes, drops pairs whose `[$X]` condition is false, and lets a
//! `FileSystem/SearchPaths` block of `gameinfo_branchspecific.gi` replace the main one. It walks `SearchPaths` in
//! order; only whole key names count, case ignored. Each value is joined to the `game` folder and normalised
//! (`/` to `\`, repeated separators, `./`, `../`). Every path added is scanned for `pak01_dir.vpk` ..
//! `pak99_dir.vpk`, and every pak of any path is searched before every loose folder.

use std::path::Path;

use s2_kv1::{Block, Document, Options, Pair, Symbols};

use crate::addons::parse_slot;

/// One search path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPath {
    /// The path ID: `GAME`, `GAMEBIN`, `MOD`, `ADDONS`, `OFFICIAL_ADDONS` or `DEFAULT_WRITE_PATH`.
    pub id: String,
    /// The engine's absolute form: `\` separators, a folder ends with `\`. A pak is `...\pak07.vpk` for
    /// `pak07_dir.vpk`.
    pub path: String,
    /// The `SearchPaths` key that added it, as written; empty for a path the engine adds itself.
    pub key: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Kind {
    Folder,
    /// A value naming a `.vpk` file.
    Vpk,
    /// `pakNN_dir.vpk` found in a folder: its number.
    Pak(u8),
}

/// The machine's settings that change which lines count.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Settings {
    /// The UI language; `Game_UILanguage` lines count when it is not English.
    pub language: String,
    /// The voice language for `Game_AudioLanguage`; the UI language when empty.
    pub audio_language: String,
    /// Low-violence mode, for `Game_LowViolence`.
    pub low_violence: bool,
    /// `Game_NonTools` lines count outside the tools.
    pub non_tools: bool,
    /// What `[$X]` conditions mean.
    pub symbols: Symbols,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { language: "english".into(), audio_language: String::new(), low_violence: false, non_tools: true, symbols: Symbols::default() }
    }
}

impl Settings {
    #[must_use]
    pub fn with_language(mut self, language: &str) -> Self {
        language.clone_into(&mut self.language);
        self
    }

    #[must_use]
    pub fn with_audio_language(mut self, language: &str) -> Self {
        language.clone_into(&mut self.audio_language);
        self
    }

    #[must_use]
    pub fn with_low_violence(mut self, on: bool) -> Self {
        self.low_violence = on;
        self
    }

    #[must_use]
    pub fn with_non_tools(mut self, on: bool) -> Self {
        self.non_tools = on;
        self
    }

    #[must_use]
    pub fn with_symbols(mut self, symbols: Symbols) -> Self {
        self.symbols = symbols;
        self
    }
}

fn is_sep(c: u8) -> bool {
    c == b'\\' || c == b'/'
}

fn sep_or_colon(c: u8) -> bool {
    is_sep(c) || c == b':'
}

/// The engine's path clean-up: repeated separators, `./`, a final `\.`, `..` steps and `$VAR` roots; every
/// separator becomes `sep`. False, and the path half done, when `..` would climb past a drive.
fn remove_dot_slashes(s: &mut Vec<u8>, sep: u8) -> bool {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    if s.first().copied().is_some_and(is_sep) {
        out.push(s[0]);
        i = 1;
    }
    let mut prev = false;
    for &c in &s[i..] {
        let here = is_sep(c);
        if !(here && prev) {
            out.push(c);
        }
        prev = here;
    }
    let mut t = Vec::with_capacity(out.len());
    let mut i = 0;
    while i < out.len() {
        let dot = out[i] == b'.' && out.get(i + 1).copied().is_some_and(is_sep);
        if dot && (i == 0 || matches!(out[i - 1], b':' | b'\\' | b'/')) {
            i += 2;
        } else {
            t.push(out[i]);
            i += 1;
        }
    }
    let n = t.len();
    if n > 2 && t[n - 1] == b'.' && is_sep(t[n - 2]) {
        t.truncate(n - 2);
    }
    let ok = climb(&mut t);
    for c in &mut t {
        if is_sep(*c) {
            *c = sep;
        }
    }
    *s = t;
    ok
}

// `..` steps, after `$VAR`, `${..}`, `$(..)` and `%VAR%` roots which they never climb past.
fn climb(t: &mut Vec<u8>) -> bool {
    let at = |t: &Vec<u8>, i: usize| t.get(i).copied().unwrap_or(0);
    let mut floor = 0;
    let mut cur = 0;
    while at(t, cur) != 0 {
        if at(t, cur) == b'.' && at(t, cur + 1) == b'.' && (at(t, cur + 2) == 0 || is_sep(at(t, cur + 2))) {
            if cur <= floor + 1 || !sep_or_colon(t[cur - 1]) {
                floor = cur + 2;
                cur += 2;
                continue;
            }
            let mut src = cur + 2;
            let mut d = cur - 2;
            if t[d] == b':' || t[d + 1] == b':' {
                return false;
            }
            while d > floor && !sep_or_colon(t[d]) {
                d -= 1;
            }
            if t[d] == b':' {
                d += 1;
                if at(t, src) != 0 {
                    src += 1;
                }
            } else if d == 0 && is_sep(at(t, src)) && t[d] != b'\\' && t[d] != b'/' {
                src += 1;
            }
            t.drain(d..src);
            cur = d;
            continue;
        }
        let c = at(t, cur);
        if (c == b'$' || c == b'%') && (cur == floor || is_sep(at(t, cur.wrapping_sub(1)))) {
            let mut end = cur + 1;
            let brace = match (c, at(t, end)) {
                (b'$', b'{') => Some((b'{', b'}')),
                (b'$', b'(') => Some((b'(', b')')),
                _ => None,
            };
            if let Some((open, close)) = brace {
                let mut depth = 1;
                end = cur + 2;
                loop {
                    let b = at(t, end);
                    if b == 0 {
                        return true;
                    }
                    if b == close {
                        depth -= 1;
                    } else if b == open {
                        depth += 1;
                    }
                    end += 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            while at(t, end) != 0 && !is_sep(at(t, end)) {
                end += 1;
            }
            let last = at(t, end - 1);
            let root = match (c, brace) {
                (b'$', None) => true,
                (b'$', Some((_, close))) => last == close,
                _ => last == b'%',
            };
            if root {
                floor = end;
                cur = end;
                continue;
            }
        }
        cur += 1;
    }
    true
}

/// `value` joined to `base` and normalised as the engine stores a search path (folders end with `\`).
pub fn engine_path(base: &Path, value: &str) -> String {
    let base = base.to_string_lossy();
    let mut s = base.as_bytes().to_vec();
    if !s.last().copied().is_some_and(is_sep) {
        s.push(b'\\');
    }
    s.extend_from_slice(value.as_bytes());
    for c in &mut s {
        if *c == b'/' {
            *c = b'\\';
        }
    }
    remove_dot_slashes(&mut s, b'\\');
    if !is_vpk(&s) {
        if !s.last().copied().is_some_and(is_sep) {
            s.push(b'\\');
        }
        remove_dot_slashes(&mut s, b'\\');
    }
    String::from_utf8_lossy(&s).into_owned()
}

// The extension of the last part is `vpk`, case ignored.
fn is_vpk(s: &[u8]) -> bool {
    let name = s.rsplit(|&c| is_sep(c)).next().unwrap_or(s);
    name.iter().rposition(|&c| c == b'.').is_some_and(|i| name[i + 1..].eq_ignore_ascii_case(b"vpk"))
}

/// What is wrong with a `gameinfo.gi` the engine cannot use.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum GameInfoError {
    #[error("{file}: {reason}")]
    Parse { file: &'static str, reason: String },
}

fn parse(bytes: &[u8], file: &'static str) -> Result<Document, GameInfoError> {
    Document::parse_with(bytes, Options::default().with_escapes(false)).map_err(|e| GameInfoError::Parse { file, reason: e.to_string() })
}

/// The first pair named `key` that the engine keeps.
fn find<'a>(block: &'a Block, key: &str, s: &Symbols) -> Option<&'a Pair> {
    block.iter().find(|p| p.holds(s) && p.key().eq_ignore_ascii_case(key))
}

// `GameInfo` is the file's first kept block; `FileSystem/SearchPaths` the first of each name in it.
fn search_block<'a>(doc: &'a Document, s: &Symbols) -> Option<&'a Pair> {
    let root = doc.root().iter().find(|p| p.holds(s) && p.block().is_some())?.block()?;
    find(find(root, "FileSystem", s)?.block()?, "SearchPaths", s)
}

/// The search paths `gameinfo.gi` (and `gameinfo_branchspecific.gi`, if given) make, in the order they are added,
/// without the paks found in them: see [`mount_order`]. `game_dir` is the install's `game` folder. Without a
/// `FileSystem/SearchPaths` key the engine mounts nothing from the file.
pub fn search_paths(gameinfo: &[u8], branch: Option<&[u8]>, game_dir: &Path, settings: &Settings) -> Result<Vec<SearchPath>, GameInfoError> {
    let s = &settings.symbols;
    let main = parse(gameinfo, "gameinfo.gi")?;
    let branch = branch.map(|b| parse(b, "gameinfo_branchspecific.gi")).transpose()?;
    let Some(block) = branch.as_ref().and_then(|b| search_block(b, s)).or_else(|| search_block(&main, s)) else { return Ok(Vec::new()) };
    let mut w = Walk { out: Vec::new(), game_dir };
    let (mut first_game, mut has_mod, mut has_write) = (None::<String>, false, false);
    for p in block.block().into_iter().flatten() {
        let (Some(value), true) = (p.text(), p.holds(s)) else { continue };
        let key = p.key();
        let lower = key.to_ascii_lowercase();
        match lower.as_str() {
            "game_audiolanguage" | "game_uilanguage" => {
                let lang = if lower == "game_audiolanguage" && !settings.audio_language.is_empty() { &settings.audio_language } else { &settings.language };
                if lang.is_empty() || lang.eq_ignore_ascii_case("english") {
                    continue;
                }
                if let Some(v) = replace_language(&value, lang) {
                    w.add("GAME", &v, &key);
                }
            }
            "game_lowviolence" if settings.low_violence => w.add("GAME", &value, &key),
            "game_nontools" if settings.non_tools => w.add("GAME", &value, &key),
            "game" => {
                w.add("GAME", &value, &key);
                w.add("GAMEBIN", &format!("{value}\\bin\\win64"), &key);
                w.add("GAMEBIN", &format!("{value}\\bin"), &key);
                first_game.get_or_insert_with(|| value.clone().into_owned());
            }
            "mod" => {
                has_mod = true;
                w.add("MOD", &value, &key);
            }
            "addonroot" => w.add("ADDONS", &value, &key),
            "officialaddonroot" => w.add("OFFICIAL_ADDONS", &value, &key),
            "write" if !has_write => {
                has_write = true;
                w.add("DEFAULT_WRITE_PATH", &value, &key);
            }
            _ => {}
        }
    }
    let first = first_game.unwrap_or_default();
    if !has_mod {
        w.add("MOD", &first, "");
    }
    if !has_write {
        w.add("DEFAULT_WRITE_PATH", &first, "");
    }
    w.add("GAME", "core", "");
    Ok(w.out)
}

// The value with `*LANGUAGE*` (case ignored) replaced; `None` when it has none.
fn replace_language(value: &str, lang: &str) -> Option<String> {
    let at = value.to_ascii_lowercase().find("*language*")?;
    Some(format!("{}{lang}{}", &value[..at], &value[at + "*language*".len()..]))
}

struct Walk<'a> {
    out: Vec<SearchPath>,
    game_dir: &'a Path,
}

impl Walk<'_> {
    // A path already there under the same ID is not added again.
    fn add(&mut self, id: &str, value: &str, key: &str) {
        let path = engine_path(self.game_dir, value);
        if self.out.iter().any(|p| p.id == id && p.path == path) {
            return;
        }
        let kind = if is_vpk(path.as_bytes()) { Kind::Vpk } else { Kind::Folder };
        self.out.push(SearchPath { id: id.into(), path, key: key.into(), kind });
    }
}

/// The search order: the paks each folder holds (by `list`, the folder's file names in the order the OS gives them),
/// then the folders. Within each group, the order the paths were added.
pub fn mount_order(paths: &[SearchPath], mut list: impl FnMut(&str) -> Vec<String>) -> Vec<SearchPath> {
    let mut paks = Vec::new();
    let mut loose = Vec::new();
    for p in paths {
        if p.kind != Kind::Folder {
            paks.push(p.clone());
            continue;
        }
        loose.push(p.clone());
        for name in list(&p.path) {
            let Some(n) = parse_slot(&name) else { continue };
            let path = format!("{}pak{n:02}.vpk", p.path);
            if !paks.iter().any(|q: &SearchPath| q.id == p.id && q.path.eq_ignore_ascii_case(&path)) {
                paks.push(SearchPath { id: p.id.clone(), path, key: p.key.clone(), kind: Kind::Pak(n) });
            }
        }
    }
    paks.extend(loose);
    paks
}

/// [`mount_order`] with the folders read from disk.
pub fn mount_order_on_disk(paths: &[SearchPath]) -> Vec<SearchPath> {
    mount_order(paths, |dir| std::fs::read_dir(dir).map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default())
}

// Case-insensitive, as the Windows file system compares names.
fn same_path(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
}

/// Whether `dir` is a folder search path under the `GAME` ID: files in it are found by the game.
pub fn reads_as_game(paths: &[SearchPath], dir: &Path) -> bool {
    let want = engine_path(dir, "");
    let real = |p: &str| std::fs::canonicalize(p).ok();
    paths
        .iter()
        .filter(|p| p.id == "GAME" && p.kind == Kind::Folder)
        .any(|p| same_path(&p.path, &want) || matches!((real(&p.path), real(&want)), (Some(a), Some(b)) if a == b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(s: &str) -> String {
        let mut b = s.as_bytes().to_vec();
        remove_dot_slashes(&mut b, b'\\');
        String::from_utf8(b).unwrap()
    }

    #[test]
    fn dot_slashes() {
        assert_eq!(clean(r"a\\b"), r"a\b");
        assert_eq!(clean(r"\\server\share"), r"\\server\share");
        assert_eq!(clean(r"a\.\b"), r"a\b");
        assert_eq!(clean(r".\a"), r"a");
        assert_eq!(clean(r"a\b\."), r"a\b");
        assert_eq!(clean(r"a\b\..\c"), r"a\c");
        assert_eq!(clean(r"b\..\c"), r"c");
        assert_eq!(clean(r"C:\a\..\b"), r"C:\b");
        assert_eq!(clean(r"..\a"), r"..\a");
        assert_eq!(clean(r"\..\a"), r"\..\a");
        assert_eq!(clean(r"a\$ROOT\..\b"), r"a\$ROOT\..\b");
        assert_eq!(clean(r"x\..\..\y"), r"..\y");
        assert_eq!(clean("a/b"), r"a\b");
    }

    #[test]
    fn any_path_is_handled() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let alphabet = b"./\\:$%{}()aZ.";
        for _ in 0..20_000 {
            let mut s = Vec::new();
            for _ in 0..(seed % 24) {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                s.push(alphabet[(seed % alphabet.len() as u64) as usize]);
            }
            let mut t = s.clone();
            remove_dot_slashes(&mut t, b'\\');
            assert!(t.len() <= s.len());
            let _ = engine_path(Path::new("C:\\g"), &String::from_utf8_lossy(&s));
        }
    }

    #[test]
    fn vpk_names() {
        assert!(is_vpk(br"a\b\x.VPK"));
        assert!(!is_vpk(br"a\b.vpk\c"));
        assert!(!is_vpk(br"a\b"));
    }
}
