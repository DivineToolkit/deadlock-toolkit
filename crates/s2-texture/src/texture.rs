use std::borrow::Cow;
use std::ffi::c_int;
use std::sync::OnceLock;

use s2_resource::{FourCC, Resource, ResourceError};

use crate::header::{u16_at, u32_at};
use crate::layout::{self, Compression, Layout, Level};
use crate::{sheet, ycocg, Error, ExtraKind, Header, Result, Sheet, HEADER_LEN};

/// Largest buffer a decompressed mip or a decoded image may take by default: 1 GiB.
pub const MAX_BYTES: usize = 1 << 30;

/// Memory bounds for reading; build with [`Limits::new`] or `Limits::default()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// Largest buffer a decompressed mip or a decoded image may take; `replace_with` and `unpacked_with` also bound the mips' total by it.
    pub max_bytes: usize,
}

impl Limits {
    /// Limits with `max_bytes` as the bound.
    pub const fn new(max_bytes: usize) -> Self {
        Limits { max_bytes }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Limits::new(MAX_BYTES)
    }
}

/// A compiled texture read in place: the container, the DATA block with its typed header, and the pixel data after it.
#[derive(Debug, Clone)]
pub struct Texture<'a> {
    resource: Resource<'a>,
    data: &'a [u8],
    header: Header,
    pixels: &'a [u8],
    ycocg: OnceLock<bool>,
}

impl<'a> Texture<'a> {
    /// Reads the container and the texture header. The mip layout is checked by [`Texture::layout`].
    /// The pixels start where the last block ends, which is the container's size field in every game texture.
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        let resource = Resource::parse(bytes)?;
        let (index, data) = resource.find(FourCC::DATA).ok_or(ResourceError::MissingBlock(FourCC::DATA))?;
        // The pixels follow the DATA block, which is the last block.
        if resource.blocks()[index].offset.map(|at| at + data.len()) != Some(resource.header().end()) {
            return Err(Error::DataNotLast);
        }
        let header = Header::parse(data)?;
        Ok(Texture { pixels: resource.trailing(), resource, data, header, ycocg: OnceLock::new() })
    }

    /// The container the texture was read from.
    pub fn resource(&self) -> &Resource<'a> {
        &self.resource
    }

    /// The typed view of the DATA block's header.
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The DATA block: the header, the extra data and anything after it.
    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    /// Everything after the DATA block: the mips, or an inline PNG or JPEG.
    pub fn pixels(&self) -> &'a [u8] {
        self.pixels
    }

    /// The payload of the first extra entry of this kind.
    pub fn extra(&self, kind: ExtraKind) -> Option<&'a [u8]> {
        let e = self.header.find(kind)?;
        self.data.get(e.offset..e.offset + e.size)
    }

    /// Where every mip and layer sits in the pixel data, or why the data does not fit.
    pub fn layout(&self) -> Result<Layout> {
        layout::compute(&self.header, self.data, self.pixels.len())
    }

    /// Width and height from the fill-to-power-of-two entry, as stored.
    pub fn fill_size(&self) -> Option<(u16, u16)> {
        let p = self.extra(ExtraKind::FILL_TO_POWER_OF_TWO)?;
        Some((u16_at(p, 2)?, u16_at(p, 4)?))
    }

    /// The picture's size at mip 0: the fill size when the stored size is that padded to a power of two (at least 4)
    /// on each axis, else the stored size. A texture packed from several pictures has the size of the first there,
    /// often one pixel, and is all picture. The file states no such rule: it is read off how the two sizes lie.
    pub fn display_size(&self) -> (u16, u16) {
        let (w, h) = (self.header.width, self.header.height);
        let padded = |full: u16, own: u16| full == own || u32::from(full) == u32::from(own).next_power_of_two().max(4);
        match self.fill_size() {
            Some((fw, fh)) if fw > 0 && fh > 0 && padded(w, fw) && padded(h, fh) => (fw, fh),
            _ => (w, h),
        }
    }

    /// [`Texture::display_size`] halved `mip` times, at least 1.
    pub fn display_mip_size(&self, mip: u8) -> (u32, u32) {
        let (w, h) = self.display_size();
        let half = |v: u16| u32::from(v).checked_shr(u32::from(mip)).unwrap_or(0).max(1);
        (half(w), half(h))
    }

    /// Whether the edit info names the YCoCg conversion.
    pub fn is_ycocg(&self) -> bool {
        *self.ycocg.get_or_init(|| ycocg::detect(&self.resource))
    }

    /// The sprite sheet, if the texture has one.
    pub fn sheet(&self) -> Option<Result<Sheet>> {
        let e = self.header.find(ExtraKind::SHEET)?;
        Some(sheet::parse(self.data, e.offset))
    }

    /// One whole mip, every layer, decompressed when stored compressed.
    pub fn mip(&self, mip: u8) -> Result<Cow<'a, [u8]>> {
        self.mip_with(mip, Limits::default())
    }

    /// [`Texture::mip`] with `limits` on the decompressed size.
    pub fn mip_with(&self, mip: u8, limits: Limits) -> Result<Cow<'a, [u8]>> {
        let layout = self.layout()?;
        let level = layout.levels.get(usize::from(mip)).ok_or(Error::Target { mip, layer: 0, mips: self.header.mip_count, layers: 0 })?;
        self.level_bytes(level, limits)
    }

    /// One layer of one mip: `layer` is `slice * faces + face`.
    pub fn layer(&self, mip: u8, layer: u32) -> Result<Cow<'a, [u8]>> {
        self.layer_with(mip, layer, Limits::default())
    }

    /// [`Texture::layer`] with `limits` on the decompressed size.
    pub fn layer_with(&self, mip: u8, layer: u32, limits: Limits) -> Result<Cow<'a, [u8]>> {
        let layout = self.layout()?;
        let target = |layers| Error::Target { mip, layer, mips: self.header.mip_count, layers };
        let level = layout.levels.get(usize::from(mip)).ok_or(target(0))?;
        if layer >= level.layers {
            return Err(target(level.layers));
        }
        let bytes = self.level_bytes(level, limits)?;
        let range = (layer as usize).checked_mul(level.face_bytes).and_then(|at| Some(at..at.checked_add(level.face_bytes)?));
        let range = range.filter(|r| r.end <= bytes.len()).ok_or(Error::Layout { need: u64::MAX, have: bytes.len() })?;
        Ok(match bytes {
            Cow::Borrowed(b) => Cow::Borrowed(&b[range]),
            Cow::Owned(v) => Cow::Owned(v[range].to_vec()),
        })
    }

    pub(crate) fn level_bytes(&self, level: &Level, limits: Limits) -> Result<Cow<'a, [u8]>> {
        let stored = self.pixels.get(level.offset..level.offset.saturating_add(level.stored_bytes));
        let stored = stored.ok_or(Error::Layout { need: (level.offset as u64).saturating_add(level.stored_bytes as u64), have: self.pixels.len() })?;
        if level.compression == Compression::None {
            return Ok(Cow::Borrowed(stored));
        }
        if level.raw_bytes > limits.max_bytes {
            return Err(Error::TooLarge { mip: level.mip, size: level.raw_bytes as u64, max: limits.max_bytes });
        }
        let out = match level.compression {
            Compression::Lz4 => lz4(stored, level.raw_bytes),
            _ => zstd(stored, level.raw_bytes),
        };
        out.map(Cow::Owned).ok_or(Error::Decompress { mip: level.mip })
    }

    /// The file with `data` as its DATA block and `pixels` after it; every other block and the header stay as read.
    pub fn rebuild(&self, data: Vec<u8>, pixels: Vec<u8>) -> Result<Vec<u8>> {
        self.rebuild_red(None, data, pixels)
    }

    /// [`Texture::rebuild`] with the RED2 block replaced too when `red` is given.
    pub(crate) fn rebuild_red(&self, red: Option<Vec<u8>>, data: Vec<u8>, pixels: Vec<u8>) -> Result<Vec<u8>> {
        let mut buf = self.resource.to_buf();
        if let Some(red) = red {
            buf.replace_kind(FourCC::RED2, red)?;
        }
        buf.replace_kind(FourCC::DATA, data)?;
        buf.set_tail(pixels);
        Ok(buf.encode())
    }

    /// The file with a fill-to-power-of-two entry of `width` x `height`: an existing one takes the size, else one is
    /// added with the game's 128-byte payload. Panorama draws the image at this size. [`Texture::display_size`] gives it
    /// only when the stored size is it padded to a power of two; [`Texture::fill_size`] always does.
    pub fn with_fill_size(&self, width: u16, height: u16) -> Result<Vec<u8>> {
        if width == 0 || height == 0 {
            return Err(Error::Zero { what: "fill size" });
        }
        let mut data = self.data.to_vec();
        if let Some(e) = self.header.find(ExtraKind::FILL_TO_POWER_OF_TWO) {
            if e.size < 6 {
                return Err(Error::FillEntry { size: e.size });
            }
            let slot = data.get_mut(e.offset + 2..e.offset + 6).ok_or(Error::FillEntry { size: e.size })?;
            slot[..2].copy_from_slice(&width.to_le_bytes());
            slot[2..].copy_from_slice(&height.to_le_bytes());
            return self.rebuild(data, self.pixels.to_vec());
        }
        let count = self.header.extra.len();
        let table = if count == 0 { HEADER_LEN } else { 32 + u32_at(&data, 32).map_or(0, |v| v as usize) };
        let end = table + 12 * count;
        // Payloads after the table move 12 bytes on; offsets count from their own field.
        for (i, e) in self.header.extra.iter().enumerate().filter(|(_, e)| e.offset >= end) {
            let at = table + 12 * i + 4;
            let rel = (e.offset - at + 12) as u32;
            data[at..at + 4].copy_from_slice(&rel.to_le_bytes());
        }
        let rel = (data.len() + 12 - (end + 4)) as u32;
        let entry: Vec<u8> = [3u32, rel, 128].iter().flat_map(|v| v.to_le_bytes()).collect();
        data.splice(end..end, entry);
        let mut payload = vec![0u8; 128];
        payload[2..4].copy_from_slice(&width.to_le_bytes());
        payload[4..6].copy_from_slice(&height.to_le_bytes());
        data.extend_from_slice(&payload);
        data[32..36].copy_from_slice(&((table - 32) as u32).to_le_bytes());
        data[36..40].copy_from_slice(&(count as u32 + 1).to_le_bytes());
        self.rebuild(data, self.pixels.to_vec())
    }

    /// Every mip stored raw: the compressed mip table, if any, lists the raw sizes, which the game reads as is. Slack after a table's mips is dropped.
    pub fn unpacked(&self) -> Result<Vec<u8>> {
        self.unpacked_with(Limits::default())
    }

    /// [`Texture::unpacked`] with `limits`: `max_bytes` bounds each mip and the pixels together.
    pub fn unpacked_with(&self, limits: Limits) -> Result<Vec<u8>> {
        let layout = self.layout()?;
        let Some(table) = layout.table else { return self.rebuild(self.data.to_vec(), self.pixels.to_vec()) };
        let size: u64 = layout.levels.iter().map(|l| l.raw_bytes as u64).sum();
        if size > limits.max_bytes as u64 {
            return Err(Error::UnpackedTooLarge { size, max: limits.max_bytes });
        }
        let mut pixels = Vec::new();
        for level in layout.levels.iter().rev() {
            pixels.extend_from_slice(&self.level_bytes(level, limits)?);
        }
        let mut data = self.data.to_vec();
        raw_sizes(&mut data, table.sizes_at, &layout.levels);
        self.rebuild(data, pixels)
    }
}

/// Sets every entry of a compressed mip table to the mip's raw size.
pub(crate) fn raw_sizes(data: &mut [u8], sizes_at: usize, levels: &[Level]) {
    for level in levels {
        let at = sizes_at + 4 * usize::from(level.mip);
        if let Some(slot) = data.get_mut(at..at + 4) {
            slot.copy_from_slice(&(level.raw_bytes as u32).to_le_bytes());
        }
    }
}

fn lz4(src: &[u8], size: usize) -> Option<Vec<u8>> {
    let (Ok(n_src), Ok(n_dst)) = (c_int::try_from(src.len()), c_int::try_from(size)) else { return None };
    let mut dst = vec![0u8; size];
    // SAFETY: both buffers are valid for the lengths passed; liblz4 never writes past `size`.
    let n = unsafe { lz4_sys::LZ4_decompress_safe(src.as_ptr().cast(), dst.as_mut_ptr().cast(), n_src, n_dst) };
    (n == n_dst).then_some(dst)
}

// One 4-byte RLE block expands to 128 KiB, so no frame holds more than this many bytes per stored byte.
const ZSTD_RATIO: u64 = 1 << 15;

/// How much to reserve for a frame that must give `size` bytes: its own content size when it states one, never more than the frame can hold.
fn zstd_reserve(src: &[u8], size: usize) -> Option<usize> {
    if size as u64 > (src.len() as u64).saturating_mul(ZSTD_RATIO) {
        return None;
    }
    match zstd_safe::get_frame_content_size(src).ok()? {
        Some(n) if n != size as u64 => None,
        Some(_) => Some(size),
        // No content size: start small and grow in `zstd`.
        None => Some(size.min(src.len().saturating_mul(4).max(4096))),
    }
}

fn zstd(src: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut cap = zstd_reserve(src, size)?;
    loop {
        let mut dst = Vec::with_capacity(cap);
        match zstd_safe::decompress(&mut dst, src) {
            Ok(n) => return (n == size && dst.len() == size).then_some(dst),
            Err(_) if cap < size => cap = cap.saturating_mul(2).min(size),
            Err(_) => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use s2_resource::FourCC;

    use super::*;
    use crate::testutil::{file_with, lz4, mip_table, ramp, zstd, Tex};
    use crate::{Flags, Format};

    // 8x4 BGRA, 2 mips: mip 1 (32 bytes) then mip 0 (128 bytes).
    fn bgra() -> (Tex, Vec<u8>) {
        let mut t = Tex::new(28, 8, 4, 2);
        t.extra = vec![(1, vec![7; 16]), (3, vec![0, 0, 6, 0, 3, 0])];
        (t, ramp(32 + 128, 0))
    }

    #[test]
    fn a_texture_is_read_in_place_and_written_back() {
        let (t, px) = bgra();
        let f = t.file(&px);
        let tex = Texture::parse(&f).unwrap();
        assert_eq!((tex.data(), tex.pixels()), (&t.data()[..], &px[..]));
        assert_eq!(tex.extra(ExtraKind::FALLBACK_BITS), Some(&[7u8; 16][..]));
        assert_eq!((tex.fill_size(), tex.display_size(), tex.display_mip_size(1), tex.display_mip_size(40)), (Some((6, 3)), (6, 3), (3, 1), (1, 1)));
        let l = tex.layout().unwrap();
        let at: Vec<_> = l.levels.iter().map(|v| (v.width, v.height, v.offset, v.stored_bytes)).collect();
        assert_eq!(at, [(8, 4, 32, 128), (4, 2, 0, 32)]);
        assert_eq!((l.slack, l.table), (0, None));
        assert_eq!(&tex.mip(0).unwrap()[..], &px[32..]);
        assert_eq!(tex.rebuild(tex.data().to_vec(), tex.pixels().to_vec()).unwrap(), f);
        assert_eq!(tex.unpacked().unwrap(), f);
        assert!(!tex.is_ycocg());
    }

    #[test]
    fn the_pixels_start_at_the_size_field() {
        let (t, px) = bgra();
        let f = t.file(&px);
        let tex = Texture::parse(&f).unwrap();
        assert_eq!(f.len() - tex.pixels().len(), tex.resource().header().size as usize);
    }

    #[test]
    fn a_fill_size_is_set_or_added_after_the_last_entry() {
        // With an entry: only its size changes.
        let (t, px) = bgra();
        let out = Texture::parse(&t.file(&px)).unwrap().with_fill_size(16, 8).unwrap();
        let back = Texture::parse(&out).unwrap();
        assert_eq!((back.fill_size(), back.data().len(), back.pixels()), (Some((16, 8)), t.data().len(), &px[..]));
        // Without one: a 12-byte entry after the thumbnail's, a 128-byte payload at the end, the thumbnail kept.
        let mut t = Tex::new(28, 8, 4, 2);
        t.extra = vec![(1, vec![7; 16])];
        let out = Texture::parse(&t.file(&px)).unwrap().with_fill_size(8, 4).unwrap();
        let back = Texture::parse(&out).unwrap();
        let kinds: Vec<_> = back.header().extra.iter().map(|e| (e.kind.0, e.offset, e.size)).collect();
        assert_eq!(kinds, [(1, 64, 16), (3, 80, 128)]);
        assert_eq!((back.extra(ExtraKind::FALLBACK_BITS), back.fill_size(), back.display_size()), (Some(&[7u8; 16][..]), Some((8, 4)), (8, 4)));
        assert_eq!((&back.data()[80..86], back.data().len(), back.pixels()), (&[0, 0, 8, 0, 4, 0][..], 208, &px[..]));
        // No extra data at all: the table starts right after the header.
        let out = Texture::parse(&Tex::new(28, 8, 4, 2).file(&px)).unwrap().with_fill_size(8, 4).unwrap();
        let back = Texture::parse(&out).unwrap();
        assert_eq!((back.fill_size(), &back.data()[32..40]), (Some((8, 4)), &[8, 0, 0, 0, 1, 0, 0, 0][..]));
        assert!(matches!(back.with_fill_size(0, 4), Err(Error::Zero { what: "fill size" })));
    }

    #[test]
    fn a_fill_entry_too_small_to_hold_a_size_is_refused() {
        let (mut t, px) = bgra();
        t.extra[1].1 = vec![9; 4];
        let f = t.file(&px);
        assert!(matches!(Texture::parse(&f).unwrap().with_fill_size(8, 4), Err(Error::FillEntry { size: 4 })));
    }

    #[test]
    fn a_fill_size_keeps_every_payload_whole() {
        let table = mip_table(1, &[32, 128]);
        let mut t = Tex::new(28, 8, 4, 2);
        t.extra = vec![(1, vec![7; 16]), (4, table.clone()), (9, vec![5; 3])];
        let px = ramp(32 + 128, 0);
        let check = |data: Vec<u8>| {
            let f = file_with(&[(FourCC::RED2, b"red2".to_vec())], &data, &px);
            let before = Texture::parse(&f).unwrap();
            let out = before.with_fill_size(8, 4).unwrap();
            let after = Texture::parse(&out).unwrap();
            assert_eq!(after.fill_size(), Some((8, 4)));
            for kind in [1, 4, 9] {
                assert_eq!(after.extra(ExtraKind(kind)), before.extra(ExtraKind(kind)), "kind {kind}");
            }
            assert_eq!(after.pixels(), &px[..]);
        };
        check(t.data());
        // The table does not follow the header directly.
        let mut d = t.data();
        d.splice(40..40, [0xEE; 8]);
        d[32..36].copy_from_slice(&16u32.to_le_bytes());
        check(d);
        // An existing fill entry in front of later ones.
        t.extra = vec![(3, vec![0, 0, 6, 0, 3, 0]), (4, table), (9, vec![5; 3])];
        check(t.data());
    }

    #[test]
    fn a_fill_size_larger_than_the_texture_is_not_the_display_size() {
        let (mut t, px) = bgra();
        t.extra[1].1 = vec![0, 0, 0, 4, 0, 4];
        let f = t.file(&px);
        let tex = Texture::parse(&f).unwrap();
        assert_eq!((tex.fill_size(), tex.display_size()), (Some((1024, 1024)), (8, 4)));
    }

    #[test]
    fn a_fill_size_the_stored_size_does_not_pad_is_not_the_display_size() {
        let (mut t, px) = bgra();
        for (fill, shown) in [([6, 3], (6, 3)), ([8, 4], (8, 4)), ([1, 1], (8, 4)), ([2, 3], (8, 4)), ([4, 3], (8, 4))] {
            t.extra[1].1 = vec![0, 0, fill[0], 0, fill[1], 0];
            assert_eq!(Texture::parse(&t.file(&px)).unwrap().display_size(), shown, "{fill:?}");
        }
    }

    #[test]
    fn a_padded_axis_is_the_same_size_or_the_next_power_of_two_from_four() {
        // One pixel pads to four; a side that is no power of two may be stored as it is.
        for (w, h, fill, shown) in [(4, 4, [1, 1], (1, 1)), (6, 4, [6, 3], (6, 3))] {
            let mut t = Tex::new(28, w, h, 1);
            t.extra = vec![(3, vec![0, 0, fill[0], 0, fill[1], 0])];
            let f = t.file(&ramp(4 * usize::from(w) * usize::from(h), 0));
            assert_eq!(Texture::parse(&f).unwrap().display_size(), shown, "{w}x{h} {fill:?}");
        }
    }

    #[test]
    fn extra_bytes_before_the_smallest_mip_are_slack() {
        let (t, px) = bgra();
        let mut more = vec![9; 3];
        more.extend_from_slice(&px);
        let f = t.file(&more);
        let l = Texture::parse(&f).unwrap().layout().unwrap();
        assert_eq!((l.slack, l.levels[0].offset, l.levels[1].offset), (3, 35, 3));
    }

    #[test]
    fn cube_faces_are_layers_of_each_mip() {
        let mut t = Tex::new(1, 8, 8, 2);
        t.flags = Flags::CUBE.0;
        // DXT1: 32 bytes a face at mip 0, 8 at mip 1; 6 faces each.
        let px = ramp(6 * 8 + 6 * 32, 1);
        let f = t.file(&px);
        let tex = Texture::parse(&f).unwrap();
        let l = tex.layout().unwrap();
        assert_eq!((l.levels[0].layers, l.levels[0].face_bytes, l.levels[0].offset), (6, 32, 48));
        assert_eq!(&tex.layer(0, 5).unwrap()[..], &px[48 + 160..48 + 192]);
        assert_eq!(&tex.layer(1, 2).unwrap()[..], &px[16..24]);
        assert!(matches!(tex.layer(0, 6), Err(Error::Target { mip: 0, layer: 6, layers: 6, .. })));
        assert!(matches!(tex.layer(2, 0), Err(Error::Target { mip: 2, .. })));
    }

    #[test]
    fn layers_are_array_count_times_faces_and_depth_counts_only_for_volumes() {
        // Mips 2, 1, 0 of a 4x4 DXT1 volume: 1, 2 and 4 slices of 8 bytes, no padding to 4.
        let mut t = Tex::new(1, 4, 4, 3);
        (t.flags, t.depth) = (Flags::VOLUME.0, 4);
        let f = t.file(&ramp(8 + 16 + 32, 0));
        let l = Texture::parse(&f).unwrap().layout().unwrap();
        let at: Vec<_> = l.levels.iter().map(|v| (v.depth, v.layers, v.raw_bytes)).collect();
        assert_eq!(at, [(4, 4, 32), (2, 2, 16), (1, 1, 8)]);
        // An array of 3 cubes is 18 layers a mip; a depth without a flag is ignored.
        let mut arr = Tex::new(1, 4, 4, 1);
        (arr.flags, arr.depth) = (Flags::ARRAY.0 | Flags::CUBE.0, 3);
        let f = arr.file(&ramp(18 * 8, 0));
        assert_eq!(Texture::parse(&f).unwrap().layout().unwrap().levels[0].layers, 18);
        let mut flat = Tex::new(1, 4, 4, 1);
        flat.depth = 5;
        let f = flat.file(&ramp(8, 0));
        let l = Texture::parse(&f).unwrap().layout().unwrap();
        assert_eq!((l.levels[0].layers, l.slack), (1, 0));
    }

    #[test]
    fn lz4_and_zstd_mips_are_read_and_unpacked_raw() {
        // 16x16 RGBA8888, 3 mips: mip 0 compressed, the smaller ones stored raw.
        let (m0, m1, m2) = (vec![5u8; 1024], ramp(256, 3), ramp(64, 9));
        for (method, packed) in [(1, lz4(&m0)), (2, zstd(&m0))] {
            let mut t = Tex::new(4, 16, 16, 3);
            t.extra = vec![(4, mip_table(method, &[packed.len() as u32, 256, 64]))];
            let px = [&m2[..], &m1, &packed].concat();
            let f = t.file(&px);
            let tex = Texture::parse(&f).unwrap();
            let l = tex.layout().unwrap();
            let kinds: Vec<_> = l.levels.iter().map(|v| v.compression).collect();
            let want = if method == 1 { Compression::Lz4 } else { Compression::Zstd };
            assert_eq!(kinds, [want, Compression::None, Compression::None]);
            assert_eq!((&tex.mip(0).unwrap()[..], &tex.mip(1).unwrap()[..]), (&m0[..], &m1[..]));
            let raw = tex.unpacked().unwrap();
            let back = Texture::parse(&raw).unwrap();
            assert_eq!(back.pixels(), &[&m2[..], &m1, &m0].concat()[..]);
            assert!(back.layout().unwrap().levels.iter().all(|v| v.compression == Compression::None));
            let mut d = t.clone();
            d.extra = vec![(4, mip_table(method, &[1024, 256, 64]))];
            assert_eq!(back.data(), &d.data()[..]);
        }
    }

    #[test]
    fn unpacking_is_bound_by_the_limit_on_the_total() {
        // 4096x4096 RGBA8888 of zeros packs into a few KB and unpacks to 64 MiB.
        let packed = zstd(&vec![0u8; 4096 * 4096 * 4]);
        let mut t = Tex::new(4, 4096, 4096, 1);
        t.extra = vec![(4, mip_table(2, &[packed.len() as u32]))];
        let f = t.file(&packed);
        let tex = Texture::parse(&f).unwrap();
        let small = Limits::new(1 << 20);
        assert!(matches!(tex.unpacked_with(small), Err(Error::TooLarge { .. } | Error::UnpackedTooLarge { .. })));
        assert_eq!(tex.unpacked().unwrap().len(), f.len() - packed.len() + 4096 * 4096 * 4);
        // Each mip is under the limit, together they are not: 1024 + 256 + 64 bytes against 1100.
        let (m0, m1, m2) = (vec![5u8; 1024], ramp(256, 3), ramp(64, 9));
        let mut t = Tex::new(4, 16, 16, 3);
        let p0 = lz4(&m0);
        t.extra = vec![(4, mip_table(1, &[p0.len() as u32, 256, 64]))];
        let f = t.file(&[&m2[..], &m1, &p0].concat());
        let tex = Texture::parse(&f).unwrap();
        assert!(matches!(tex.unpacked_with(Limits::new(1100)), Err(Error::UnpackedTooLarge { size: 1344, max: 1100 })));
        assert!(tex.unpacked_with(Limits::new(1344)).is_ok());
    }

    #[test]
    fn a_zstd_frame_is_not_trusted_to_reserve_what_it_claims() {
        let zeros = zstd(&vec![0u8; 65536]);
        assert_eq!(zstd_reserve(&zeros, 65536), Some(65536));
        // A frame header claiming 1 GiB in 9 bytes, then one that claims another size than the mip's.
        let claim = [&[0x28u8, 0xB5, 0x2F, 0xFD, 0xA0][..], &(1u32 << 30).to_le_bytes()].concat();
        assert_eq!(zstd_reserve(&claim, 1 << 30), None);
        assert_eq!(zstd_reserve(&zeros, 65535), None);
        assert_eq!(super::zstd(&claim, 1 << 30), None);
        // A frame without a content size still unpacks, growing from a small start.
        let mut c = zstd_safe::CCtx::create();
        let (data, mut out) = (ramp(70000, 1), Vec::with_capacity(zstd_safe::compress_bound(70000)));
        c.compress_stream2(
            &mut zstd_safe::OutBuffer::around(&mut out),
            &mut zstd_safe::InBuffer::around(&data),
            zstd_safe::zstd_sys::ZSTD_EndDirective::ZSTD_e_continue,
        )
        .unwrap();
        c.compress_stream2(
            &mut zstd_safe::OutBuffer::around(&mut out),
            &mut zstd_safe::InBuffer::around(&[]),
            zstd_safe::zstd_sys::ZSTD_EndDirective::ZSTD_e_end,
        )
        .unwrap();
        assert_eq!(zstd_safe::get_frame_content_size(&out).unwrap(), None);
        assert_eq!(super::zstd(&out, 70000), Some(data));
        assert_eq!(super::zstd(&out, 70001), None);
    }

    #[test]
    fn array_times_volume_that_overflows_is_an_error_not_a_panic() {
        let both = Flags::ARRAY.0 | Flags::VOLUME.0;
        // Overflows in debug builds.
        let mut t = Tex::new(4, 65535, 65535, 1);
        (t.flags, t.depth) = (both, 65535);
        let f = t.file(&[0; 64]);
        assert!(matches!(Texture::parse(&f).unwrap().layout(), Err(Error::Layout { .. })));
        // Wraps to exactly the pixel length in release builds.
        let mut t = Tex::new(4, 31943, 62659, 1);
        (t.flags, t.depth) = (both, 48001);
        let f = t.file(&vec![0; 322_132]);
        let tex = Texture::parse(&f).unwrap();
        assert!(matches!(tex.layout(), Err(Error::Layout { .. })));
        assert!(tex.layer(0, 0).is_err());
        assert!(tex.mip(0).is_err());
    }

    #[test]
    fn a_flat_texture_may_have_depth_0() {
        let mut t = Tex::new(4, 4, 4, 1);
        t.depth = 0;
        let f = t.file(&[3; 64]);
        let tex = Texture::parse(&f).unwrap();
        assert_eq!(tex.layout().unwrap().levels[0].layers, 1);
        assert_eq!(tex.unpacked().unwrap(), f);
        t.flags = Flags::VOLUME.0;
        let f = t.file(&[3; 64]);
        assert!(matches!(Texture::parse(&f).unwrap().layout(), Err(Error::Zero { what: "depth" })));
    }

    #[test]
    fn a_codec_other_than_lz4_and_zstd_means_raw_mips() {
        for method in [0, 3, 7] {
            // Stored sizes that look compressed, a count that differs: all ignored.
            let mut t = Tex::new(4, 16, 16, 2);
            t.extra = vec![(4, mip_table(method, &[100]))];
            let f = t.file(&ramp(1280, 0));
            let tex = Texture::parse(&f).unwrap();
            let l = tex.layout().unwrap();
            assert!(l.table.is_none() && l.levels.iter().all(|v| v.compression == Compression::None), "method {method}");
            assert_eq!(tex.unpacked().unwrap(), f);
            assert_eq!(&tex.mip(0).unwrap()[..], &ramp(1280, 0)[256..]);
        }
    }

    #[test]
    fn mip_tables_that_cannot_be_right_are_errors() {
        let mip = |sizes: &[u32], method: u32| {
            let mut t = Tex::new(4, 16, 16, sizes.len() as u8);
            t.extra = vec![(4, mip_table(method, sizes))];
            let f = t.file(&vec![0; 2048]);
            Texture::parse(&f).unwrap().layout().err()
        };
        assert!(matches!(mip(&[2000], 1), Some(Error::MipTable(_))));
        assert!(matches!(mip(&[0], 1), Some(Error::MipTable(_))));
        assert!(matches!(mip(&[3], 1), Some(Error::MipTable("a stored size does not fit its method"))));
        let mut t = Tex::new(4, 16, 16, 2);
        t.extra = vec![(4, mip_table(1, &[1024]))];
        let f = t.file(&[0; 1280]);
        assert!(matches!(Texture::parse(&f).unwrap().layout(), Err(Error::MipTable("its mip count differs from the header's"))));
    }

    #[test]
    fn a_corrupt_compressed_mip_is_an_error() {
        let mut t = Tex::new(4, 16, 16, 1);
        t.extra = vec![(4, mip_table(1, &[20]))];
        let f = t.file(&[0xF0; 20]);
        assert!(matches!(Texture::parse(&f).unwrap().mip(0), Err(Error::Decompress { mip: 0 })));
        let small = Limits::new(512);
        assert!(matches!(Texture::parse(&f).unwrap().mip_with(0, small), Err(Error::TooLarge { mip: 0, size: 1024, max: 512 })));
    }

    #[test]
    fn a_level_outside_the_pixels_is_an_error() {
        let (t, px) = bgra();
        let f = t.file(&px);
        let tex = Texture::parse(&f).unwrap();
        let mut level = tex.layout().unwrap().levels[0];
        level.offset = 100;
        assert!(matches!(tex.level_bytes(&level, Limits::default()), Err(Error::Layout { need: 228, have: 160 })));
        level.offset = usize::MAX;
        assert!(tex.level_bytes(&level, Limits::default()).is_err());
    }

    #[test]
    fn an_inline_image_has_no_mips() {
        let t = Tex::new(16, 4, 4, 1);
        let f = t.file(b"\x89PNG\r\n\x1a\n....");
        let tex = Texture::parse(&f).unwrap();
        assert_eq!((tex.header().format, tex.layout().unwrap().levels.len()), (Format::PNG_RGBA8888, 0));
    }

    #[test]
    fn the_old_edit_info_names_ycocg_in_plain_text() {
        let t = Tex::new(2, 4, 4, 1);
        let f = file_with(&[(FourCC::REDI, b"..Texture Compiler Version Image YCoCg Conversion..".to_vec())], &t.data(), &[0; 16]);
        assert!(Texture::parse(&f).unwrap().is_ycocg());
    }

    #[test]
    fn unreadable_layouts_are_errors_and_the_file_still_rewrites() {
        let mut t = Tex::new(4, 16, 16, 1);
        let f = t.file(&[0; 100]);
        let tex = Texture::parse(&f).unwrap();
        assert!(matches!(tex.layout(), Err(Error::Layout { need: 1024, have: 100 })));
        assert_eq!(tex.rebuild(tex.data().to_vec(), tex.pixels().to_vec()).unwrap(), f);
        for (fmt, mips, w, err) in [(4u8, 17u8, 16u16, "mips"), (4, 0, 16, "zero"), (4, 1, 0, "zero"), (99, 1, 16, "format")] {
            (t.format, t.mips, t.width) = (fmt, mips, w);
            let f = t.file(&[0; 100]);
            let e = Texture::parse(&f).unwrap().layout().unwrap_err();
            let ok = match err {
                "mips" => matches!(e, Error::MipCount(17)),
                "zero" => matches!(e, Error::Zero { .. }),
                _ => matches!(e, Error::Format(Format(99))),
            };
            assert!(ok, "{e}");
        }
    }

    #[test]
    fn data_must_be_the_last_block() {
        let t = Tex::new(4, 1, 1, 1);
        let mut buf = s2_resource::ResourceBuf::new(1);
        buf.push(FourCC::DATA, t.data()).unwrap();
        buf.push(FourCC::RED2, b"red2".to_vec()).unwrap();
        assert!(matches!(Texture::parse(&buf.encode()), Err(Error::DataNotLast)));
        assert!(matches!(Texture::parse(b"short"), Err(Error::Resource(_))));
    }
}
