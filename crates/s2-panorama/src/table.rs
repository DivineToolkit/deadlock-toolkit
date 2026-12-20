//! The image table: entries by path, edits, and the table rebuilt from what a file names.
//!
//! The engine copies each style and layout entry's size into one size dictionary per kind (last loaded wins, styles
//! before layouts); a `vpdi` table is read but its entries never reach the dictionary. The size is used only for a
//! texture with no size of its own: one with a kind-3 fill size, or an inline DXT5 image (formats 17, 18, 30, whose
//! header size is passed on), ignores every table. So a larger image is shipped by giving the texture that size,
//! not by patching tables.
//!
//! The compiler's table holds every `s2r://` image URL a style names that ends in `.vtex` or `.vsvg`, and every
//! compiled image reference of a layout, in source-name order (476 of 479 styles, 472 of 472 layouts; the three
//! styles that leave out shipped images are `popups/popup_settings`, `tooltips/citadel_tooltip_keybind_map` and
//! `tooltips/tooltip_base`, and `post_game/citadel_db_page_post_game_new` has one entry out of order).

use crate::data::check_path;
use crate::{Data, Error, ImageRef, Result};

/// What the compiler records for an image: the texture's header size (0x0 for a vector image) and the CRC of
/// its source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImageInfo {
    pub width: u16,
    pub height: u16,
    pub source_crc: u32,
}

/// A table rebuilt from references: the entries, and the references `lookup` did not know (left out).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rebuilt {
    pub images: Vec<ImageRef>,
    pub left_out: Vec<String>,
}

/// Whether a resource path names an image the table records: a texture or a vector image.
pub fn is_image(path: &str) -> bool {
    let p = path.as_bytes();
    let ends = |ext: &[u8]| p.len() >= ext.len() && p[p.len() - ext.len()..].eq_ignore_ascii_case(ext);
    ends(b".vtex") || ends(b".vsvg")
}

/// The source file name an image was compiled from: `a/x_png.vtex` -> `a/x.png`, `a/x.vsvg` -> `a/x.svg`.
/// Tables are sorted by this name, so `x.png` comes before `x_nolines.png`.
pub fn source_name(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    if let Some(stem) = lower.strip_suffix(".vsvg") {
        return format!("{stem}.svg");
    }
    if let Some(stem) = lower.strip_suffix(".vtex") {
        if let Some((name, ext)) = stem.rsplit_once('_') {
            if crate::link::IMAGE_EXTENSIONS.contains(&ext) {
                return format!("{name}.{ext}");
            }
        }
        return stem.to_owned();
    }
    lower
}

// The engine's dictionary key: caseless, `\` read as `/`.
fn same_path(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).all(|(x, y)| slash(x).eq_ignore_ascii_case(&slash(y)))
}

fn slash(b: u8) -> u8 {
    if b == b'\\' {
        b'/'
    } else {
        b
    }
}

/// The compiler's table for these references: images only, lowercase, once each, in source-name order;
/// a reference `lookup` does not know is left out, as the compiler leaves out images it found no source for.
pub fn rebuild<'a>(refs: impl IntoIterator<Item = &'a str>, mut lookup: impl FnMut(&str) -> Option<ImageInfo>) -> Rebuilt {
    let mut paths: Vec<String> = refs.into_iter().filter(|r| is_image(r)).map(|r| r.replace('\\', "/").to_ascii_lowercase()).collect();
    paths.sort();
    paths.dedup();
    paths.sort_by_cached_key(|p| source_name(p));
    let mut out = Rebuilt::default();
    for path in paths {
        match lookup(&path) {
            Some(i) => out.images.push(ImageRef { path, width: i.width, height: i.height, source_crc: Some(i.source_crc) }),
            None => out.left_out.push(path),
        }
    }
    out
}

impl Data {
    fn table_mut(&mut self) -> Result<&mut Vec<ImageRef>> {
        if !self.kind().has_table() {
            return Err(Error::NoTable(self.kind()));
        }
        Ok(&mut self.images)
    }

    /// The entry for `path` as the engine finds it: case ignored, `\` read as `/`.
    pub fn image(&self, path: &str) -> Option<&ImageRef> {
        self.images.iter().find(|i| same_path(&i.path, path))
    }

    /// Sets the recorded size of an entry; the length of DATA does not change.
    pub fn set_size(&mut self, path: &str, width: u16, height: u16) -> Result<()> {
        let entry = self.table_mut()?.iter_mut().find(|i| same_path(&i.path, path)).ok_or_else(|| Error::NoImage(path.to_owned()))?;
        entry.width = width;
        entry.height = height;
        Ok(())
    }

    /// Adds an entry where the compiler would put it (source-name order); returns its index.
    pub fn add_image(&mut self, image: ImageRef) -> Result<usize> {
        check_path(&image.path)?;
        if self.image(&image.path).is_some() {
            return Err(Error::ImageExists(image.path));
        }
        let table = self.table_mut()?;
        if table.len() >= usize::from(u16::MAX) {
            return Err(Error::TooManyImages { count: table.len() + 1 });
        }
        let key = source_name(&image.path);
        let at = table.iter().position(|i| source_name(&i.path) > key).unwrap_or(table.len());
        table.insert(at, image);
        Ok(at)
    }

    /// Removes the entry for `path` and returns it.
    pub fn remove_image(&mut self, path: &str) -> Result<ImageRef> {
        let table = self.table_mut()?;
        let at = table.iter().position(|i| same_path(&i.path, path)).ok_or_else(|| Error::NoImage(path.to_owned()))?;
        Ok(table.remove(at))
    }

    /// Replaces the whole table, in the given order.
    pub fn set_images(&mut self, images: Vec<ImageRef>) -> Result<()> {
        if images.len() > usize::from(u16::MAX) {
            return Err(Error::TooManyImages { count: images.len() });
        }
        for (n, i) in images.iter().enumerate() {
            check_path(&i.path)?;
            if images[..n].iter().any(|j| same_path(&i.path, &j.path)) {
                return Err(Error::ImageExists(i.path.clone()));
            }
        }
        *self.table_mut()? = images;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    fn info(w: u16, h: u16) -> Option<ImageInfo> {
        Some(ImageInfo { width: w, height: h, source_crc: 7 })
    }

    #[test]
    fn source_names_order_the_table() {
        assert_eq!(source_name("a/x_png.vtex"), "a/x.png");
        assert_eq!(source_name("a/x_nolines_png.vtex"), "a/x_nolines.png");
        assert_eq!(source_name("a/b_c.vsvg"), "a/b_c.svg");
        assert_eq!(source_name("a/odd.vtex"), "a/odd");
        let r = rebuild(["a/x_nolines_png.vtex", "a/x_png.vtex", "a/s.vcss", "A/X_PNG.vtex", "a/b.vsvg"], |p| info(if p.ends_with("vsvg") { 0 } else { 4 }, 2));
        let paths: Vec<_> = r.images.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(paths, ["a/b.vsvg", "a/x_png.vtex", "a/x_nolines_png.vtex"]);
        assert_eq!((r.images[0].width, r.images[1].width, r.images[1].source_crc), (0, 4, Some(7)));
    }

    #[test]
    fn unknown_images_are_left_out() {
        let r = rebuild(["a/x_png.vtex", "a/gone.vsvg"], |p| if p.contains("gone") { None } else { info(1, 1) });
        assert_eq!((r.images.len(), r.left_out), (1, vec!["a/gone.vsvg".to_owned()]));
    }

    #[test]
    fn edits_find_entries_as_the_engine_does() {
        let mut d = Data::new(Kind::Style, 3);
        assert_eq!(d.add_image(ImageRef::new("p/x_nolines_png.vtex", 1, 1, Some(1)).unwrap()).unwrap(), 0);
        assert_eq!(d.add_image(ImageRef::new("p/x_png.vtex", 1, 1, Some(2)).unwrap()).unwrap(), 0);
        assert_eq!(d.add_image(ImageRef::new("p/z.vsvg", 0, 0, Some(3)).unwrap()).unwrap(), 2);
        assert!(matches!(d.add_image(ImageRef::new("P\\X_PNG.vtex", 1, 1, None).unwrap()), Err(Error::ImageExists(_))));
        d.set_size("P\\X_png.VTEX", 1562, 512).unwrap();
        assert_eq!(d.image("p/x_png.vtex").map(|i| (i.width, i.height)), Some((1562, 512)));
        assert!(matches!(d.set_size("p/none.vtex", 1, 1), Err(Error::NoImage(_))));
        assert_eq!(d.remove_image("p/z.vsvg").unwrap().source_crc, Some(3));
        assert_eq!(d.images().len(), 2);
        let back = Data::parse(&d.to_bytes(), Kind::Style, 3).unwrap();
        assert_eq!(back, d);
    }

    #[test]
    fn kinds_without_a_table_refuse_edits() {
        let mut d = Data::new(Kind::Script, 2);
        assert!(matches!(d.set_images(Vec::new()), Err(Error::NoTable(Kind::Script))));
        assert!(matches!(d.add_image(ImageRef::new("a.vsvg", 0, 0, None).unwrap()), Err(Error::NoTable(_))));
        let mut d = Data::new(Kind::Layout, 3);
        let dup = vec![ImageRef::new("a.vsvg", 0, 0, None).unwrap(), ImageRef::new("A.vsvg", 0, 0, None).unwrap()];
        assert!(matches!(d.set_images(dup), Err(Error::ImageExists(_))));
        let bad = ImageRef { path: "a".repeat(300), width: 0, height: 0, source_crc: None };
        assert!(matches!(d.set_images(vec![bad]), Err(Error::PathTooLong { .. })));
    }
}
