use crate::{Error, Kind, Result};

/// Bytes of a table path before its NUL: the engine reads paths into 260 bytes.
///
/// The crate is stricter than the engine here: the engine cuts a longer path to 259 bytes and reads a path that is
/// not UTF-8 as bytes, where the crate refuses both (no game file has either).
pub const MAX_PATH: usize = 259;

/// The resource version from which every table entry carries a source CRC.
pub const SOURCE_CRC_VERSION: u16 = 3;

/// One image table entry.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImageRef {
    /// Compiled resource path without `_c`, as stored: `panorama/images/a_png.vtex`.
    pub path: String,
    pub width: u16,
    pub height: u16,
    /// CRC of the image's source file; stored only from resource version 3, read and dropped by the engine.
    pub source_crc: Option<u32>,
}

impl ImageRef {
    /// An entry the engine can read: the path fits and has no NUL.
    pub fn new(path: impl Into<String>, width: u16, height: u16, source_crc: Option<u32>) -> Result<Self> {
        let path = path.into();
        check_path(&path)?;
        Ok(Self { path, width, height, source_crc })
    }
}

pub(crate) fn check_path(path: &str) -> Result<()> {
    if path.len() > MAX_PATH {
        return Err(Error::PathTooLong { len: path.len(), max: MAX_PATH });
    }
    if path.contains('\0') {
        return Err(Error::PathNul);
    }
    Ok(())
}

/// The DATA block of a Panorama file split into its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Data {
    kind: Kind,
    lead: u32,
    // A style's source CRC: its lead is this XOR the CRC-32 of its body.
    source: u32,
    source_crcs: bool,
    pub(crate) images: Vec<ImageRef>,
    body: Vec<u8>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.at.checked_add(n)?;
        let out = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(out)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn string(&mut self) -> Option<&[u8]> {
        let rest = self.bytes.get(self.at..)?;
        let end = rest.iter().position(|&b| b == 0)?;
        self.at += end + 1;
        rest.get(..end)
    }
}

impl Data {
    /// Splits DATA as `CPanoramaTypeManager` reads it; `resource_version` is the container's (u16 at offset 6).
    pub fn parse(data: &[u8], kind: Kind, resource_version: u16) -> Result<Self> {
        let source_crcs = resource_version >= SOURCE_CRC_VERSION;
        if !kind.has_table() {
            return Ok(Self { kind, lead: 0, source: 0, source_crcs, images: Vec::new(), body: data.to_vec() });
        }
        let mut r = Reader { bytes: data, at: 0 };
        let short = |entry, count| Error::Truncated { len: data.len(), entry, count };
        let lead = r.u32().ok_or(short(0, 0))?;
        let count = usize::from(r.u16().ok_or(short(0, 0))?);
        // Each entry takes at least 5 bytes, so the guess stays within the input.
        let mut images = Vec::with_capacity(count.min(data.len() / 5));
        for index in 0..count {
            let path = r.string().ok_or(short(index, count))?;
            if path.len() > MAX_PATH {
                return Err(Error::PathTooLong { len: path.len(), max: MAX_PATH });
            }
            let path = std::str::from_utf8(path).map_err(|_| Error::PathNotUtf8 { index })?.to_owned();
            let width = r.u16().ok_or(short(index, count))?;
            let height = r.u16().ok_or(short(index, count))?;
            let source_crc = if source_crcs { Some(r.u32().ok_or(short(index, count))?) } else { None };
            images.push(ImageRef { path, width, height, source_crc });
        }
        let body = data.get(r.at..).unwrap_or_default().to_vec();
        let source = if kind == Kind::Style { lead ^ crc32fast::hash(&body) } else { lead };
        Ok(Self { kind, lead, source, source_crcs, images, body })
    }

    /// An empty DATA of this kind for this resource version.
    pub fn new(kind: Kind, resource_version: u16) -> Self {
        Self { kind, lead: 0, source: 0, source_crcs: resource_version >= SOURCE_CRC_VERSION, images: Vec::new(), body: Vec::new() }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The lead u32 that is written: for a vector image the CRC-32 of the body; for a style the CRC-32 of the body
    /// XOR the CRC-32 of its source `.css` (the compiler's formula, 479 of 479 game styles against the source CRC in
    /// RED2), so it follows a body edit and keeps the source part; for others the stored one.
    ///
    /// Layouts store the CRC-32 of their source `.xml`, dynamic images 0. The engine keeps the value and compares it
    /// only when a file changes while the game runs (hot reload: equal and non-zero means the reload is skipped); it
    /// is never checked at load.
    pub fn lead(&self) -> u32 {
        match self.kind {
            Kind::VectorImage => crc32fast::hash(&self.body),
            Kind::Style => self.source ^ crc32fast::hash(&self.body),
            _ => self.lead,
        }
    }

    /// The CRC-32 of the source file the lead carries: a style's `.css` (lead XOR CRC-32 of the body as read) or a
    /// layout's `.xml` (the lead); `None` for other kinds.
    pub fn source_crc(&self) -> Option<u32> {
        matches!(self.kind, Kind::Style | Kind::Layout).then_some(self.source)
    }

    /// The lead u32 as read (0 for kinds without one).
    pub fn stored_lead(&self) -> u32 {
        self.lead
    }

    /// Sets the lead of a style, layout or dynamic images file for the current body; a vector image's lead follows
    /// its body, and so does a style's after a later body edit.
    pub fn set_lead(&mut self, lead: u32) -> Result<()> {
        match self.kind {
            Kind::Style => {
                self.source = lead ^ crc32fast::hash(&self.body);
                Ok(())
            }
            Kind::Layout | Kind::DynamicImages => {
                self.lead = lead;
                self.source = lead;
                Ok(())
            }
            kind => Err(Error::NoLead(kind)),
        }
    }

    /// Whether table entries carry the source CRC (resource version 3 or more).
    pub fn has_source_crcs(&self) -> bool {
        self.source_crcs
    }

    /// The image table in stored order; empty for scripts and manifests.
    pub fn images(&self) -> &[ImageRef] {
        &self.images
    }

    /// The bytes after the table: CSS, SVG or script text, or nothing.
    pub fn body(&self) -> &[u8] {
        &self.body
    }

    /// The body as text; the game's text bodies are UTF-8 with no BOM and no NUL.
    pub fn text(&self) -> Result<&str> {
        Ok(std::str::from_utf8(&self.body)?)
    }

    /// Replaces the body; nothing in DATA records its length.
    pub fn set_body(&mut self, body: impl Into<Vec<u8>>) {
        self.body = body.into();
    }

    /// DATA as the engine reads it: lead, count, entries, body. A missing source CRC is written as 0.
    pub fn to_bytes(&self) -> Vec<u8> {
        if !self.kind.has_table() {
            return self.body.clone();
        }
        let table: usize = self.images.iter().map(|i| i.path.len() + 5 + if self.source_crcs { 4 } else { 0 }).sum();
        let mut out = Vec::with_capacity(6 + table + self.body.len());
        out.extend_from_slice(&self.lead().to_le_bytes());
        // Edits keep the count within u16.
        out.extend_from_slice(&u16::try_from(self.images.len()).unwrap_or(u16::MAX).to_le_bytes());
        for i in &self.images {
            out.extend_from_slice(i.path.as_bytes());
            out.push(0);
            out.extend_from_slice(&i.width.to_le_bytes());
            out.extend_from_slice(&i.height.to_le_bytes());
            if self.source_crcs {
                out.extend_from_slice(&i.source_crc.unwrap_or(0).to_le_bytes());
            }
        }
        out.extend_from_slice(&self.body);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // lead, one entry with a source CRC, then the body.
    fn style_v3() -> Vec<u8> {
        let mut d = vec![0x2b, 0xa2, 0x37, 0xcc, 1, 0];
        d.extend_from_slice(b"panorama/images/a_png.vtex\0");
        d.extend_from_slice(&[0x80, 0, 0x40, 0, 0xb0, 0x5f, 0x51, 0x8c]);
        d.extend_from_slice(b".a{width: 10px;}");
        d
    }

    #[test]
    fn style_data_splits_and_comes_back() {
        let d = style_v3();
        let data = Data::parse(&d, Kind::Style, 3).unwrap();
        assert_eq!(data.lead(), 0xcc37_a22b);
        assert_eq!(data.images(), [ImageRef { path: "panorama/images/a_png.vtex".into(), width: 128, height: 64, source_crc: Some(0x8c51_5fb0) }]);
        assert_eq!(data.text().unwrap(), ".a{width: 10px;}");
        assert_eq!(data.to_bytes(), d);
        // The lead is the body's CRC XOR the source's: an edit changes the body part only.
        let src = 0xcc37_a22b ^ crc32fast::hash(b".a{width: 10px;}");
        assert_eq!(data.source_crc(), Some(src));
        let mut e = data.clone();
        e.set_body(&b".a{width: 20px;}"[..]);
        assert_eq!(e.lead(), src ^ crc32fast::hash(b".a{width: 20px;}"));
        e.set_lead(7).unwrap();
        assert_eq!(e.lead(), 7);
    }

    #[test]
    fn below_version_3_entries_have_no_crc() {
        let mut d = vec![1, 2, 3, 4, 1, 0];
        d.extend_from_slice(b"a.vsvg\0");
        d.extend_from_slice(&[0, 0, 0, 0]);
        d.extend_from_slice(b"body");
        let data = Data::parse(&d, Kind::Layout, 2).unwrap();
        assert_eq!(data.images()[0].source_crc, None);
        assert_eq!(data.body(), b"body");
        assert_eq!(data.to_bytes(), d);
        // The same bytes at version 3 eat the body as the CRC.
        let v3 = Data::parse(&d, Kind::Layout, 3).unwrap();
        assert_eq!((v3.images()[0].source_crc, v3.body()), (Some(u32::from_le_bytes(*b"body")), &b""[..]));
    }

    #[test]
    fn vector_image_lead_is_the_crc_of_the_body() {
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>";
        let mut d = crc32fast::hash(svg).to_le_bytes().to_vec();
        d.extend_from_slice(&[0, 0]);
        d.extend_from_slice(svg);
        let mut data = Data::parse(&d, Kind::VectorImage, 2).unwrap();
        assert_eq!((data.lead(), data.stored_lead()), (crc32fast::hash(svg), crc32fast::hash(svg)));
        assert_eq!(data.to_bytes(), d);
        data.set_body(&b"<svg/>"[..]);
        assert_eq!(&data.to_bytes()[..4], crc32fast::hash(b"<svg/>").to_le_bytes());
        assert!(matches!(data.set_lead(1), Err(Error::NoLead(Kind::VectorImage))));
    }

    #[test]
    fn scripts_are_their_text() {
        let d = b"\"use strict\";";
        let data = Data::parse(d, Kind::Script, 2).unwrap();
        assert_eq!((data.lead(), data.images().len(), data.body()), (0, 0, &d[..]));
        assert_eq!(data.to_bytes(), d);
    }

    #[test]
    fn a_short_table_is_refused() {
        let d = style_v3();
        for cut in [0, 3, 5, 6, 20, 33, 36] {
            assert!(matches!(Data::parse(&d[..cut], Kind::Style, 3), Err(Error::Truncated { .. })), "{cut}");
        }
        // A count past the entries.
        let mut d = vec![0, 0, 0, 0, 0xff, 0xff];
        d.extend_from_slice(b"a\0\0\0\0\0");
        assert!(matches!(Data::parse(&d, Kind::Layout, 2), Err(Error::Truncated { entry: 1, count: 65535, .. })));
    }

    #[test]
    fn paths_the_engine_cannot_read_are_refused() {
        let mut d = vec![0, 0, 0, 0, 1, 0];
        d.extend(std::iter::repeat_n(b'a', 260));
        d.extend_from_slice(&[0, 0, 0, 0, 0]);
        assert!(matches!(Data::parse(&d, Kind::Style, 2), Err(Error::PathTooLong { len: 260, .. })));
        let d = [0, 0, 0, 0, 1, 0, 0xff, 0, 0, 0, 0, 0];
        assert!(matches!(Data::parse(&d, Kind::Style, 2), Err(Error::PathNotUtf8 { index: 0 })));
        assert!(ImageRef::new("a\0b", 0, 0, None).is_err());
        assert!(ImageRef::new("a".repeat(259), 0, 0, None).is_ok());
    }

    #[test]
    fn hostile_bytes_never_panic() {
        let d = style_v3();
        for kind in Kind::ALL {
            for cut in 0..=d.len() {
                let _ = Data::parse(&d[..cut], kind, 3);
            }
            for at in 0..d.len() {
                for b in [0x00, 0xff, b'\\', 0x80] {
                    let mut e = d.clone();
                    e[at] = b;
                    if let Ok(x) = Data::parse(&e, kind, 3) {
                        assert_eq!(Data::parse(&x.to_bytes(), kind, 3).unwrap().to_bytes(), x.to_bytes());
                    }
                }
            }
        }
    }
}
