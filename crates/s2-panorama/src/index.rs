//! Indexes over a set of Panorama files: which styles and layouts name an image (with the size each table records),
//! which layouts use a localization token, and which files include which.
//!
//! [`Index::build`] takes `(path, bytes)` pairs in the order the game searches them (the first file of a path wins,
//! as the first search path does), so the caller decides where the files come from (archives, loose folders, a mod).

use std::collections::{BTreeMap, BTreeSet};

use crate::link::{resolve, scheme, NamedPaths, Scheme};
use crate::style::ItemKind;
use crate::{File, Kind};

/// One file that names an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageUse {
    /// The style or layout, resource path without `_c`.
    pub file: String,
    /// The size its table records; `None` when the content names the image but the table has no entry.
    pub size: Option<(u16, u16)>,
}

/// The indexes of a set of files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    /// Image resource path (lowercase) -> every style and layout that names it, in file order.
    pub images: BTreeMap<String, Vec<ImageUse>>,
    /// `#token` (as written) -> every layout that uses it in a text value.
    pub tokens: BTreeMap<String, BTreeSet<String>>,
    /// File -> the styles, scripts and layouts it includes (style `@import`, layout style and script includes,
    /// layout references to other layouts).
    pub includes: BTreeMap<String, BTreeSet<String>>,
    /// Styles and layouts indexed.
    pub files: usize,
    /// Files whose table has at least one entry, and the entries of all tables.
    pub tables: usize,
    pub table_entries: usize,
    /// Files that did not read, with why.
    pub errors: Vec<(String, String)>,
}

/// A resource path for a game file path: lowercase, `/`, no `_c`.
pub fn resource_path(path: &str) -> String {
    let p = path.replace('\\', "/").to_ascii_lowercase();
    p.strip_suffix("_c").map(str::to_owned).unwrap_or(p)
}

impl Index {
    /// Indexes every style and layout of `files`; other kinds are skipped.
    pub fn build<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Self {
        let named = NamedPaths::game();
        let mut out = Index::default();
        let mut seen = BTreeSet::new();
        for (path, bytes) in files {
            let Some(kind @ (Kind::Style | Kind::Layout)) = Kind::from_path(path) else { continue };
            let file = resource_path(path);
            if !seen.insert(file.clone()) {
                continue;
            }
            if let Err(e) = out.add(&file, bytes, kind, &named) {
                out.errors.push((file, e.to_string()));
            }
        }
        out
    }

    fn add(&mut self, file: &str, bytes: &[u8], kind: Kind, named: &NamedPaths) -> crate::Result<()> {
        let f = File::parse(bytes, kind)?;
        self.files += 1;
        let table = f.data().images();
        if !table.is_empty() {
            self.tables += 1;
            self.table_entries += table.len();
        }
        let mut names: BTreeSet<String> = table.iter().map(|i| i.path.to_ascii_lowercase()).collect();
        names.extend(f.named_images()?);
        for image in names {
            let size = f.data().image(&image).map(|i| (i.width, i.height));
            self.images.entry(image).or_default().push(ImageUse { file: file.to_owned(), size });
        }
        let mut includes = BTreeSet::new();
        if kind == Kind::Style {
            let s = f.style()?;
            for u in s.urls() {
                let text = s.get(&u.span);
                if s.items().get(u.item).is_some_and(|i| i.kind == ItemKind::Import) {
                    if let Ok(p) = resolve(text, named) {
                        includes.insert(p.to_ascii_lowercase());
                    }
                }
            }
        } else {
            let l = f.layout()?;
            for r in l.references() {
                let lower = r.target.to_ascii_lowercase();
                let is_include = r.section.is_some_and(|s| s != crate::layout::NodeType::PanelAttribute) || lower.ends_with(".vxml");
                if is_include && !r.passthrough && !matches!(scheme(r.target), Some((s, _)) if s != Scheme::Resource) {
                    includes.insert(lower);
                }
            }
            for (_, t) in l.tokens() {
                self.tokens.entry(t.to_owned()).or_default().insert(file.to_owned());
            }
        }
        if !includes.is_empty() {
            self.includes.insert(file.to_owned(), includes);
        }
        Ok(())
    }

    /// The files that include `path` (a resource path).
    pub fn included_by(&self, path: &str) -> Vec<&str> {
        let p = resource_path(path);
        self.includes.iter().filter(|(_, v)| v.contains(&p)).map(|(k, _)| k.as_str()).collect()
    }

    /// Every file `path` includes, directly or through others; each once.
    pub fn includes_of(&self, path: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut todo = vec![resource_path(path)];
        while let Some(p) = todo.pop() {
            for i in self.includes.get(&p).into_iter().flatten() {
                if out.insert(i.clone()) {
                    todo.push(i.clone());
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::style;

    #[test]
    fn images_and_includes_of_styles() {
        let a = style("@import url(\"s2r://panorama/styles/b.vcss\");.a{background-image: url(\"s2r://p/x_png.vtex\");}", &[("p/x_png.vtex", 4, 2)], true);
        let b = style(".b{background-image: url(\"s2r://p/x_png.vtex\");x: url(\"s2r://p/y.vsvg\");}", &[], false);
        let files = [("panorama/styles/a.vcss_c", &a[..]), ("panorama/styles/b.vcss_c", &b[..]), ("panorama/styles/a.vcss_c", &b[..]), ("x.txt", &b"x"[..])];
        let i = Index::build(files);
        assert_eq!((i.files, i.tables, i.table_entries), (2, 1, 1));
        let uses: Vec<_> = i.images["p/x_png.vtex"].iter().map(|u| (u.file.as_str(), u.size)).collect();
        assert_eq!(uses, [("panorama/styles/a.vcss", Some((4, 2))), ("panorama/styles/b.vcss", None)]);
        assert_eq!(i.included_by("panorama/styles/b.vcss_c"), ["panorama/styles/a.vcss"]);
        assert!(i.includes_of("panorama/styles/a.vcss").contains("panorama/styles/b.vcss"));
        assert!(i.errors.is_empty());
        let bad = Index::build([("a.vcss_c", &b"junk"[..])]);
        assert_eq!(bad.errors.len(), 1);
    }
}
