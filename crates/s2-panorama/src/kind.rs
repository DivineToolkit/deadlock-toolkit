use s2_resource::FourCC;

/// What a compiled file is, from its extension: DATA carries no tag of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Kind {
    /// `vcss_c`: lead u32, image table, minified CSS text.
    Style,
    /// `vxml_c`: lead u32, image table, an empty body; the layout is the `LaCo` block.
    Layout,
    /// `vsvg_c`: CRC-32 of the body, an empty table, the SVG text.
    VectorImage,
    /// `vts_c`: the JavaScript text, no lead and no table.
    Script,
    /// `vpdi_c`: lead u32, image table, an empty body.
    DynamicImages,
    /// `vrman_c`: a resource manifest, kept whole.
    Manifest,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Style, Kind::Layout, Kind::VectorImage, Kind::Script, Kind::DynamicImages, Kind::Manifest];

    /// From a compiled or resource extension or a path ending in one: `vcss_c`, `.vcss`, `a/b.vxml_c`.
    pub fn from_path(path: &str) -> Option<Kind> {
        let ext = path.rsplit_once('.').map_or(path, |(_, e)| e);
        let ext = ext.strip_suffix("_c").or_else(|| ext.strip_suffix("_C")).unwrap_or(ext);
        Self::ALL.into_iter().find(|k| ext.eq_ignore_ascii_case(k.extension()))
    }

    /// The resource extension without `_c`.
    pub fn extension(self) -> &'static str {
        match self {
            Kind::Style => "vcss",
            Kind::Layout => "vxml",
            Kind::VectorImage => "vsvg",
            Kind::Script => "vts",
            Kind::DynamicImages => "vpdi",
            Kind::Manifest => "vrman",
        }
    }

    /// The type code the resource system registers the kind under.
    pub fn fourcc(self) -> FourCC {
        let mut code = [0; 4];
        for (c, b) in code.iter_mut().zip(self.extension().bytes()) {
            *c = b;
        }
        FourCC(code)
    }

    /// Whether DATA starts with the lead u32 and the image table (`CPanoramaTypeManager`).
    pub fn has_table(self) -> bool {
        matches!(self, Kind::Style | Kind::Layout | Kind::VectorImage | Kind::DynamicImages)
    }

    /// Whether the body after the table is text.
    pub fn is_text(self) -> bool {
        matches!(self, Kind::Style | Kind::VectorImage | Kind::Script)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_come_from_extensions() {
        assert_eq!(Kind::from_path("panorama/styles/a.vcss_c"), Some(Kind::Style));
        assert_eq!(Kind::from_path("VXML_C"), Some(Kind::Layout));
        assert_eq!(Kind::from_path(".vsvg"), Some(Kind::VectorImage));
        assert_eq!(Kind::from_path("x.vts_c"), Some(Kind::Script));
        assert_eq!(Kind::from_path("x.vtex_c"), None);
        assert_eq!(Kind::Layout.fourcc(), FourCC(*b"vxml"));
        assert_eq!(Kind::Script.fourcc(), FourCC(*b"vts\0"));
    }
}
