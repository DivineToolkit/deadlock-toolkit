//! Keeping the image table and `RERL` in step with what a file's content names.
//!
//! In every game style and layout (951 of 951) `RERL` lists exactly the table's textures, sorted, and the table
//! holds the images the content names (with three style exceptions, see [`crate::table`]). An edit through
//! [`File::sync_images`] (or the file-level edits built on it) changes only what the edit itself changed: images
//! no longer named leave the table, newly named ones join it with the size `lookup` gives, and `RERL` is set to
//! the table's textures. Entries the edit did not touch, Valve's exceptions included, stay as they are.

use s2_resource::rerl::ExtRef;

use crate::table::{is_image, ImageInfo};
use crate::{Error, File, ImageRef, Kind, Result};

/// What [`File::sync_images`] changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Synced {
    /// Table entries added.
    pub added: Vec<String>,
    /// Table entries taken out: the file no longer names them.
    pub removed: Vec<String>,
    /// Newly named images `lookup` did not know: left out of the table and `RERL`, as the compiler leaves out an
    /// image it has no source for. The engine draws such an image at its own size.
    pub left_out: Vec<String>,
}

fn key(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v.dedup();
    v
}

impl File<'_> {
    /// The images the content names for the table, lowercase, once each, sorted: a style's `s2r://` URLs that end
    /// in `.vtex` or `.vsvg` ([`crate::link::style_image_refs`]), a layout's compiled image references (feature
    /// `layout`).
    pub fn named_images(&self) -> Result<Vec<String>> {
        match self.kind() {
            Kind::Style => Ok(sorted(crate::link::style_image_refs(self.data.text()?).into_iter().map(key).collect())),
            #[cfg(feature = "layout")]
            Kind::Layout => Ok(sorted(self.layout()?.image_refs().into_iter().map(key).collect())),
            kind => Err(Error::NoReferences(kind)),
        }
    }

    /// Brings the table and `RERL` in step after the content changed from naming `before` (as
    /// [`File::named_images`] gave it before the edit). On an error nothing changes.
    pub fn sync_images(&mut self, before: &[String], mut lookup: impl FnMut(&str) -> Option<ImageInfo>) -> Result<Synced> {
        let after = self.named_images()?;
        let before = sorted(before.iter().map(|p| key(p)).collect());
        let saved = (self.data.clone(), self.replaced.clone());
        let mut out = Synced::default();
        let result = (|| {
            for p in before.iter().filter(|p| after.binary_search(p).is_err()) {
                if self.data.image(p).is_some() {
                    self.data.remove_image(p)?;
                    out.removed.push(p.clone());
                }
            }
            for p in after.iter().filter(|p| before.binary_search(p).is_err() && is_image(p)) {
                if self.data.image(p).is_some() {
                    continue;
                }
                match lookup(p) {
                    Some(i) => {
                        let crc = self.data.has_source_crcs().then_some(i.source_crc);
                        self.data.add_image(ImageRef::new(p.clone(), i.width, i.height, crc)?)?;
                        out.added.push(p.clone());
                    }
                    None => out.left_out.push(p.clone()),
                }
            }
            self.sync_rerl()
        })();
        if let Err(e) = result {
            (self.data, self.replaced) = saved;
            return Err(e);
        }
        Ok(out)
    }

    /// Sets `RERL` of a style or layout to the table's textures, sorted, as every game style and layout has it.
    pub fn sync_rerl(&mut self) -> Result<()> {
        if !matches!(self.kind(), Kind::Style | Kind::Layout) {
            return Err(Error::NoReferences(self.kind()));
        }
        let mut names: Vec<String> = self.data.images().iter().filter(|i| key(&i.path).ends_with(".vtex")).map(|i| key(&i.path)).collect();
        names.sort();
        names.dedup();
        let refs: Vec<ExtRef> = names.iter().map(|n| ExtRef::named(n)).collect();
        self.set_rerl(&refs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::style;

    fn info(w: u16, h: u16) -> Option<ImageInfo> {
        Some(ImageInfo { width: w, height: h, source_crc: 9 })
    }

    fn rerl_names(f: &File<'_>) -> Vec<String> {
        f.rerl().unwrap().into_iter().map(|r| r.name).collect()
    }

    #[test]
    fn a_style_edit_brings_table_and_rerl_along() {
        let body = ".a{background-image: url(\"s2r://p/a_png.vtex\");}.b{background-image: url(\"s2r://p/keep_png.vtex\");}";
        let bytes = style(body, &[("p/a_png.vtex", 8, 8), ("p/keep_png.vtex", 4, 4)], true);
        let mut f = File::parse(&bytes, Kind::Style).unwrap();
        let before = f.named_images().unwrap();
        assert_eq!(before, ["p/a_png.vtex", "p/keep_png.vtex"]);
        // Nothing named changed: nothing moves.
        assert_eq!(f.sync_images(&before, |_| None).unwrap(), Synced::default());
        assert_eq!(f.to_bytes().unwrap(), bytes);
        f.data_mut().set_body(body.replace("a_png.vtex", "B_PNG.vtex").replace(".b{", ".c{x: url(\"s2r://p/new.vsvg\");}.b{"));
        let s = f.sync_images(&before, |p| if p.ends_with("vsvg") { info(0, 0) } else { info(64, 32) }).unwrap();
        assert_eq!(s.added, ["p/b_png.vtex", "p/new.vsvg"]);
        assert_eq!(s.removed, ["p/a_png.vtex"]);
        let paths: Vec<_> = f.data().images().iter().map(|i| (i.path.as_str(), i.width, i.source_crc)).collect();
        assert_eq!(paths, [("p/b_png.vtex", 64, Some(9)), ("p/keep_png.vtex", 4, Some(1)), ("p/new.vsvg", 0, Some(9))]);
        assert_eq!(rerl_names(&f), ["p/b_png.vtex", "p/keep_png.vtex"]);
        let out1 = f.to_bytes().unwrap();
        let back = File::parse(&out1, Kind::Style).unwrap();
        assert_eq!(back.data().images(), f.data().images());
        assert_eq!(rerl_names(&back), ["p/b_png.vtex", "p/keep_png.vtex"]);
    }

    #[test]
    fn unknown_images_are_left_out_and_the_last_texture_drops_rerl() {
        let body = ".a{background-image: url(\"s2r://p/a_png.vtex\");}";
        let bytes = style(body, &[("p/a_png.vtex", 8, 8)], true);
        let mut f = File::parse(&bytes, Kind::Style).unwrap();
        let before = f.named_images().unwrap();
        f.data_mut().set_body(body.replace("a_png.vtex", "gone_png.vtex"));
        let s = f.sync_images(&before, |_| None).unwrap();
        assert_eq!((s.removed.len(), s.left_out.clone()), (1, vec!["p/gone_png.vtex".to_owned()]));
        assert!(f.data().images().is_empty());
        assert_eq!(f.block(s2_resource::FourCC::RERL), None);
        let out = f.to_bytes().unwrap();
        assert!(s2_resource::Resource::parse(&out).unwrap().find(s2_resource::FourCC::RERL).is_none());
    }

    #[test]
    fn a_failed_sync_changes_nothing() {
        let body = ".a{background-image: url(\"s2r://p/a_png.vtex\");}";
        let bytes = style(body, &[("p/a_png.vtex", 8, 8)], true);
        let mut f = File::parse(&bytes, Kind::Style).unwrap();
        let before = f.named_images().unwrap();
        let long = format!("p/{}_png.vtex", "x".repeat(300));
        f.data_mut().set_body(format!(".a{{background-image: url(\"s2r://{long}\");}}"));
        let table = f.data().images().to_vec();
        assert!(matches!(f.sync_images(&before, |_| info(1, 1)), Err(Error::PathTooLong { .. })));
        assert_eq!((f.data().images(), rerl_names(&f)), (&table[..], vec!["p/a_png.vtex".to_owned()]));
    }
}
