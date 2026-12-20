//! How Panorama files name other files, and the resource path the engine opens for each name.
//!
//! A reference is `s2r://path` (a resource path used as is; the engine turns its separators into `\`, which the
//! resource layer reads as `/`), `file://{name}/rest` (`{name}` from the
//! `NamedPaths` of `panorama/panorama_config.txt`), or a scheme that names no file (`http(s)://`, `raw://`,
//! `panel://`, `panel-background://`). An image name with a source extension is then turned into its compiled
//! name: `.png .tga .jpg .psd .webp` -> `<stem>_<ext>.vtex`, `.svg` -> `.vsvg`; a style, layout or script source
//! name likewise: `.css` -> `.vcss`, `.xml` -> `.vxml`, `.ts` -> `.vts`, `.js` -> `.vjs`. The game file is the
//! resource path plus `_c`.

use std::ops::Range;

/// Source extensions an image name may carry, mapped to `_<ext>.vtex`.
pub const IMAGE_EXTENSIONS: [&str; 5] = ["png", "tga", "jpg", "psd", "webp"];

/// The `NamedPaths` of the shipped `panorama/panorama_config.txt`.
pub const GAME_NAMED_PATHS: [(&str, &str); 4] =
    [("resources", "panorama"), ("config", "panorama/config"), ("images", "panorama/images"), ("localization", "panorama/localization")];

/// The `{name}` roots of `file://` references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedPaths(Vec<(String, String)>);

impl Default for NamedPaths {
    fn default() -> Self {
        Self::game()
    }
}

impl NamedPaths {
    /// The shipped values.
    pub fn game() -> Self {
        Self(GAME_NAMED_PATHS.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect())
    }

    /// From the text of `panorama_config.txt`: the pairs of its `NamedPaths` block, lowercased as the loader does.
    /// `None` when the text does not read or has no such block (the engine then warns and has no roots).
    pub fn parse(text: &[u8]) -> Option<Self> {
        let doc = s2_kv1::Document::parse(text).ok()?;
        let block = doc.root().iter().find_map(|p| p.block())?;
        let paths = block.get("NamedPaths")?.block()?;
        let pairs = paths.iter().filter_map(|p| Some((p.key().to_ascii_lowercase(), p.text()?.to_ascii_lowercase()))).collect();
        Some(Self(pairs))
    }

    /// The value of `{name}`; case is ignored.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.iter().rev().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(n, v)| (n.as_str(), v.as_str()))
    }
}

/// The scheme of a reference, as the engine tells them apart (case ignored).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Scheme {
    /// `http://`, `https://`.
    Web,
    /// `file://`.
    File,
    /// `s2r://`.
    Resource,
    /// `raw://`.
    Raw,
    /// `panel://`.
    Panel,
    /// `panel-background://`.
    PanelBackground,
}

const SCHEMES: [(&str, Scheme); 7] = [
    ("http://", Scheme::Web),
    ("https://", Scheme::Web),
    ("file://", Scheme::File),
    ("s2r://", Scheme::Resource),
    ("raw://", Scheme::Raw),
    ("panel://", Scheme::Panel),
    ("panel-background://", Scheme::PanelBackground),
];

/// The scheme and what follows it; `None` when the text starts with none of them.
pub fn scheme(text: &str) -> Option<(Scheme, &str)> {
    SCHEMES.iter().find_map(|(p, s)| {
        let head = text.get(..p.len())?;
        head.eq_ignore_ascii_case(p).then(|| (*s, &text[p.len()..]))
    })
}

/// Why a reference names no game file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Unresolved {
    #[error("an empty reference")]
    Empty,
    #[error("a {0:?} reference names no file")]
    NotAFile(Scheme),
    /// `file:///x`, `file://x` or a `{` with no `}`: the engine makes an absolute path from the working folder.
    #[error("not a game path: the engine reads it as an absolute path")]
    Absolute,
    /// The engine makes an absolute path of the rest.
    #[error("no named path {{{0}}}")]
    UnknownName(String),
}

/// `{name}/rest` -> `<value>/rest`, as `file://{name}...` is expanded; text without a leading `{` is returned as is.
pub fn expand(text: &str, named: &NamedPaths) -> Result<String, Unresolved> {
    let Some(inner) = text.strip_prefix('{') else {
        return Ok(text.to_owned());
    };
    let (name, rest) = inner.split_once('}').ok_or(Unresolved::Absolute)?;
    let value = named.get(name).filter(|v| !v.is_empty()).ok_or_else(|| Unresolved::UnknownName(name.to_owned()))?;
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    Ok(clean(&format!("{value}/{rest}")))
}

// `\` to `/`, `.` segments dropped, `..` taking out the segment before it.
fn clean(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split(['/', '\\']) {
        match p {
            "." => {}
            ".." if parts.last().is_some_and(|l| !l.is_empty() && *l != "..") => {
                parts.pop();
            }
            _ => parts.push(p),
        }
    }
    parts.join("/")
}

fn split_ext(path: &str) -> Option<(&str, &str)> {
    let name_at = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let dot = path[name_at..].rfind('.')? + name_at;
    Some((&path[..dot], &path[dot + 1..]))
}

/// The compiled image name for a source image name, as the image loader makes it; `None` when the extension is not
/// an image's (a compiled `.vtex` or `.vsvg` name is not changed by the engine and gives `None`).
pub fn image_path(path: &str) -> Option<String> {
    let (stem, ext) = split_ext(path)?;
    if IMAGE_EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        return Some(format!("{stem}_{ext}.vtex"));
    }
    ext.eq_ignore_ascii_case("svg").then(|| format!("{stem}.vsvg"))
}

/// The compiled name for a style, layout, script or vector source name; `None` for any other extension.
pub fn source_path(path: &str) -> Option<String> {
    let (stem, ext) = split_ext(path)?;
    let compiled = [("css", "vcss"), ("xml", "vxml"), ("ts", "vts"), ("js", "vjs"), ("svg", "vsvg")].into_iter().find(|(s, _)| ext.eq_ignore_ascii_case(s))?.1;
    Some(format!("{stem}.{compiled}"))
}

/// The resource path the engine opens for a reference: the scheme and `{name}` resolved, separators given as `/`
/// (the engine writes `\` for `s2r://`; the resource layer reads both alike), then a source extension turned into
/// the compiled one. Plain text is taken as the path of a layout reference: when a layout is built, a
/// `REFERENCE_COMPILED` name becomes `s2r://name` and a `REFERENCE_PASSTHROUGH` name `file://name`, so a bare
/// `{name}/rest` expands as `file://` does.
pub fn resolve(text: &str, named: &NamedPaths) -> Result<String, Unresolved> {
    let path = match scheme(text) {
        Some((Scheme::Resource, rest)) => rest.replace('\\', "/"),
        Some((Scheme::File, rest)) if rest.starts_with('{') => expand(rest, named)?,
        Some((Scheme::File, _)) => return Err(Unresolved::Absolute),
        Some((s, _)) => return Err(Unresolved::NotAFile(s)),
        None if text.starts_with('{') => expand(text, named)?,
        None => text.replace('\\', "/"),
    };
    if path.is_empty() {
        return Err(Unresolved::Empty);
    }
    Ok(image_path(&path).or_else(|| source_path(&path)).unwrap_or(path))
}

/// The game file for a resource path: `a/x_png.vtex` -> `a/x_png.vtex_c`. Names without a compiled extension
/// (`.webm` videos, `.txt`) are files as they are.
pub fn game_file(resource_path: &str) -> String {
    let compiled = split_ext(resource_path).is_some_and(|(_, e)| e.starts_with('v') && !e.ends_with("_c") && e != "webm");
    if compiled {
        format!("{resource_path}_c")
    } else {
        resource_path.to_owned()
    }
}

/// One `url(...)` of a style body: the byte range of its text (inside the quotes) and the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url<'a> {
    pub span: Range<usize>,
    pub text: &'a str,
}

/// Every `url(...)` of a style body in order: `url("x")`, `url('x')` or `url(x)`.
pub fn style_urls(body: &str) -> Vec<Url<'_>> {
    let b = body.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = find_url(b, at) {
        let mut i = found + 4;
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let (start, end) = match b.get(i) {
            Some(&q @ (b'"' | b'\'')) => {
                let end = b[i + 1..].iter().position(|&c| c == q).map(|n| i + 1 + n);
                (i + 1, end)
            }
            _ => (i, b[i..].iter().position(|&c| c == b')').map(|n| i + n)),
        };
        let Some(end) = end else { break };
        let mut stop = end;
        if start == i {
            while stop > start && b[stop - 1].is_ascii_whitespace() {
                stop -= 1;
            }
        }
        if let Some(text) = body.get(start..stop) {
            out.push(Url { span: start..stop, text });
        }
        at = end + 1;
    }
    out
}

fn find_url(b: &[u8], from: usize) -> Option<usize> {
    let rest = b.get(from..)?;
    rest.windows(4).position(|w| w.eq_ignore_ascii_case(b"url(")).map(|n| from + n)
}

/// The images a style body names for its table: `s2r://` URLs ending in `.vtex` or `.vsvg`, as written.
/// The compiler leaves `s2r://` names with a source extension (`x.png`) out of the table, though the engine
/// loads them as `x_png.vtex`.
pub fn style_image_refs(body: &str) -> Vec<&str> {
    style_urls(body)
        .into_iter()
        .filter_map(|u| scheme(u.text).filter(|(s, _)| *s == Scheme::Resource).map(|(_, r)| r))
        .filter(|r| crate::table::is_image(r))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_resolve_as_the_engine_reads_them() {
        let g = NamedPaths::game();
        assert_eq!(resolve("file://{images}/heroes/x.png", &g).unwrap(), "panorama/images/heroes/x_png.vtex");
        assert_eq!(resolve("file://{images}heroes/x.PSD", &g).unwrap(), "panorama/images/heroes/x_PSD.vtex");
        assert_eq!(resolve("FILE://{resources}/layout/./a/../t.xml", &g).unwrap(), "panorama/layout/t.vxml");
        assert_eq!(resolve("s2r://panorama/images/a.svg", &g).unwrap(), "panorama/images/a.vsvg");
        assert_eq!(resolve("s2r://panorama/images/a_png.vtex", &g).unwrap(), "panorama/images/a_png.vtex");
        assert_eq!(resolve("s2r://panorama/images/masks/r.png", &g).unwrap(), "panorama/images/masks/r_png.vtex");
        assert_eq!(resolve("s2r://panorama\\styles\\a.vcss", &g).unwrap(), "panorama/styles/a.vcss");
        assert_eq!(resolve("{resources}/videos/a.webm", &g).unwrap(), "panorama/videos/a.webm");
        assert_eq!(resolve("panorama/scripts/a.vts", &g).unwrap(), "panorama/scripts/a.vts");
        assert_eq!(resolve("panel://HeroScenePanel", &g), Err(Unresolved::NotAFile(Scheme::Panel)));
        assert_eq!(resolve("https://x", &g), Err(Unresolved::NotAFile(Scheme::Web)));
        assert_eq!(resolve("file:///c/x.png", &g), Err(Unresolved::Absolute));
        assert_eq!(resolve("file://{nope}/x.png", &g), Err(Unresolved::UnknownName("nope".into())));
        assert_eq!(resolve("file://{images", &g), Err(Unresolved::Absolute));
        assert_eq!(resolve("s2r://", &g), Err(Unresolved::Empty));
    }

    #[test]
    fn extensions_map_like_the_loaders() {
        assert_eq!(image_path("a/b.c/x.webp").as_deref(), Some("a/b.c/x_webp.vtex"));
        assert_eq!(image_path("a/x.vtex"), None);
        assert_eq!(image_path("a.b/x"), None);
        assert_eq!(source_path("x.ts").as_deref(), Some("x.vts"));
        assert_eq!(source_path("x.png"), None);
        assert_eq!(game_file("a/x_png.vtex"), "a/x_png.vtex_c");
        assert_eq!(game_file("a/v.webm"), "a/v.webm");
    }

    #[test]
    fn named_paths_come_from_the_config() {
        let text = b"\"PanoramaConfig\"\n{\n\t\"NamedPaths\"\n\t{\n\t\t\"Resources\" \"Panorama\"\n\t\t\"images\" \"panorama/images\"\n\t}\n}\n";
        let n = NamedPaths::parse(text).unwrap();
        assert_eq!(n.get("RESOURCES"), Some("panorama"));
        assert_eq!(n.iter().count(), 2);
        assert!(NamedPaths::parse(b"\"a\" { }").is_none());
    }

    #[test]
    fn style_urls_are_found_in_all_three_forms() {
        let css = ".a{background-image: url(\"s2r://p/a.vsvg\");}.b{x: URL( 'raw://q' );y: url( s2r://p/b_png.vtex )}.c{z: url(\"s2r://p/c.png\")}";
        let urls: Vec<_> = style_urls(css).into_iter().map(|u| u.text).collect();
        assert_eq!(urls, ["s2r://p/a.vsvg", "raw://q", "s2r://p/b_png.vtex", "s2r://p/c.png"]);
        let u = &style_urls(css)[0];
        assert_eq!(&css[u.span.clone()], "s2r://p/a.vsvg");
        assert_eq!(style_image_refs(css), ["p/a.vsvg", "p/b_png.vtex"]);
        assert!(style_urls("url(\"never closed").is_empty());
    }

    #[test]
    fn odd_text_never_panics() {
        let g = NamedPaths::game();
        for t in [
            "",
            "{",
            "}",
            "{}",
            "file://",
            "file://{",
            "file://{}",
            "file://{images}",
            "s2r://.",
            "..",
            "a/../..",
            "url(",
            "url(\"",
            "url( ",
            "x.",
            ".x",
            "é.png",
            "url('é')",
        ] {
            let _ = resolve(t, &g);
            let _ = style_urls(t);
            let _ = image_path(t);
            let _ = source_path(t);
            let _ = game_file(t);
        }
        assert_eq!(resolve("file://{images}/../../x.png", &g).unwrap(), "x_png.vtex");
    }
}
