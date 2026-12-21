use std::borrow::Cow;
use std::io::Cursor;

use intel_tex_2::{bc1, bc3, bc4, bc5, bc7, RSurface, RgSurface, RgbaSurface};

use crate::filter::Planes;
use crate::header::u32_at;
use crate::image::rgba_len;
use crate::mips::{AlphaMips, ColorMips};
use crate::texture::raw_sizes;
use crate::{Error, ExtraKind, Flags, Format, Header, Image, Limits, MipFilters, Pixels, Result, Texture};

impl Texture<'_> {
    /// Every mip of one layer rebuilt from `image`, which has the stored size of mip 0, as the game's compiler builds them:
    /// each mip is the one above it filtered by the mip filters the edit info names ([`Texture::mip_filters`]; box
    /// when it names none), in linear light when the texture's stored mean colour shows it was compiled as sRGB, and
    /// encoded in the texture's own format. A YCoCg DXT5 texture is written as scaled YCoCg and
    /// takes only an opaque image ([`Error::YcocgAlpha`]). For the first layer the streaming thumbnail and, on a texture
    /// with one layer, the mean colour in the header are rebuilt too. Other layers, the rest of the DATA block and the
    /// other blocks are kept; compressed mips are written raw and the mip table lists their raw sizes. A DXT1 texture
    /// takes only an opaque image too ([`Error::Dxt1Alpha`]).
    pub fn replace(&self, layer: u32, image: &Image) -> Result<Vec<u8>> {
        self.replace_with(layer, image, Limits::default())
    }

    /// [`Texture::replace`] with `limits`: `max_bytes` bounds the raw size of all mips together.
    pub fn replace_with(&self, layer: u32, image: &Image, limits: Limits) -> Result<Vec<u8>> {
        self.replace_using(layer, image, limits, self.mip_filters())
    }

    /// [`Texture::replace`] with these mip filters, which the edit info then names in place of its own (when it has a
    /// RED2 block that reads). Alpha-weighted and coverage-preserving mips need power-of-two sides
    /// ([`Error::MipFilterSize`]).
    pub fn replace_filtered(&self, layer: u32, image: &Image, filters: MipFilters) -> Result<Vec<u8>> {
        self.replace_using(layer, image, Limits::default(), filters)
    }

    fn replace_using(&self, layer: u32, image: &Image, limits: Limits, filters: MipFilters) -> Result<Vec<u8>> {
        let h = self.header();
        let format = h.format;
        if !encodable(format) {
            return Err(Error::Unsupported(format));
        }
        if h.flags.contains(Flags::VOLUME) {
            return Err(Error::Volume);
        }
        let want = (u32::from(h.width), u32::from(h.height));
        if (image.width, image.height) != want {
            return Err(Error::ImageSize { got: (image.width, image.height), want });
        }
        let layout = self.layout()?;
        let layers = layout.levels.first().map_or(0, |l| l.layers);
        if layer >= layers {
            return Err(Error::Target { mip: 0, layer, mips: h.mip_count, layers });
        }
        let size: u64 = layout.levels.iter().map(|l| l.raw_bytes as u64).sum();
        if size > limits.max_bytes as u64 {
            return Err(Error::UnpackedTooLarge { size, max: limits.max_bytes });
        }
        power_of_two(filters, h.width, h.height)?;
        charge_floats(u32::from(h.width), u32::from(h.height), filters, limits)?;
        let recipe = self.recipe(image, limits, filters)?;
        let top = rgba8(image, format)?;
        let (w, hh) = (usize::from(h.width), usize::from(h.height));
        let chain = chain(&recipe, top, w, hh, layout.levels.len());
        let mut mips = Vec::with_capacity(layout.levels.len());
        for (level, encoded) in layout.levels.iter().zip(&chain.levels) {
            let mut bytes = self.level_bytes(level, limits)?.into_owned();
            let at = layer as usize * level.face_bytes;
            bytes[at..at + level.face_bytes].copy_from_slice(encoded);
            mips.push(bytes);
        }
        let mut data = self.data().to_vec();
        // The thumbnail and the mean colour describe the first layer.
        if layer == 0 {
            self.set_thumbnail(&mut data, &recipe, &chain.thumb);
            if layers == 1 {
                set_reflectivity(&mut data, &recipe, top, w, hh, chain.mean);
            }
        }
        let mut pixels = Vec::new();
        match layout.table {
            Some(t) => raw_sizes(&mut data, t.sizes_at, &layout.levels),
            None => pixels.extend_from_slice(&self.pixels()[..layout.slack]),
        }
        for m in mips.iter().rev() {
            pixels.extend_from_slice(m);
        }
        self.rebuild_red(self.edit_info_for(filters), data, pixels)
    }

    /// The edit info renamed for `filters` when they differ from the ones it names; one that does not decode is kept
    /// as it is, as the loader never reads it.
    fn edit_info_for(&self, filters: MipFilters) -> Option<Vec<u8>> {
        (filters != self.mip_filters()).then(|| crate::mips::renamed(self.resource(), filters)).flatten()
    }

    /// The 2D texture rebuilt at `image`'s size in its own format, its mips built as [`Texture::replace`] builds them. The
    /// chain ends as the original's does: block formats stop before a side drops under 4 pixels, others go down to
    /// 1x1, and a chain cut short keeps its smallest size. The header's size and mip count, the fill-to-power-of-two
    /// entry, the thumbnail and the mean colour are set to match.
    pub fn resize(&self, image: &Image) -> Result<Vec<u8>> {
        self.resize_filtered(image, self.mip_filters())
    }

    /// [`Texture::resize`] with these mip filters, named in the edit info as [`Texture::replace_filtered`] names them.
    pub fn resize_filtered(&self, image: &Image, filters: MipFilters) -> Result<Vec<u8>> {
        self.resize_using(image, Limits::default(), filters)
    }

    /// [`Texture::resize`] with `limits`: `max_bytes` bounds the float pictures the mips are built from, for the new
    /// image and for the original's colour space guess alike.
    pub fn resize_with(&self, image: &Image, limits: Limits) -> Result<Vec<u8>> {
        self.resize_using(image, limits, self.mip_filters())
    }

    fn resize_using(&self, image: &Image, limits: Limits, filters: MipFilters) -> Result<Vec<u8>> {
        let h = self.header();
        let format = h.format;
        if !encodable(format) {
            return Err(Error::Unsupported(format));
        }
        // The depth is a layer count only with the array or volume flag.
        let deep = h.depth != 1 && (h.flags.contains(Flags::ARRAY) || h.flags.contains(Flags::VOLUME));
        if h.flags.contains(Flags::CUBE) || deep {
            return Err(Error::NotFlat);
        }
        let (width, height) = dims(image.width, image.height)?;
        power_of_two(filters, width, height)?;
        charge_floats(u32::from(width), u32::from(height), filters, limits)?;
        let recipe = self.recipe(image, limits, filters)?;
        let rgba = rgba8(image, format)?;
        let mips = chain_len(h, width, height);
        let mut data = self.data().to_vec();
        data[20..22].copy_from_slice(&width.to_le_bytes());
        data[22..24].copy_from_slice(&height.to_le_bytes());
        data[27] = mips;
        if let Some(e) = h.find(ExtraKind::FILL_TO_POWER_OF_TWO) {
            if let Some(fill) = data.get_mut(e.offset + 2..e.offset + 6) {
                fill[..2].copy_from_slice(&width.to_le_bytes());
                fill[2..].copy_from_slice(&height.to_le_bytes());
            }
        }
        let (w, hh) = (usize::from(width), usize::from(height));
        let chain = chain(&recipe, rgba, w, hh, usize::from(mips));
        self.set_thumbnail(&mut data, &recipe, &chain.thumb);
        set_reflectivity(&mut data, &recipe, rgba, w, hh, chain.mean);
        let levels = chain.levels;
        if let Some(e) = h.find(ExtraKind::COMPRESSED_MIP_SIZE) {
            let rel = u32_at(&data, e.offset + 4).ok_or(Error::MipTable("runs past the DATA block"))?;
            if u32_at(&data, e.offset + 8) != Some(u32::from(mips)) {
                return Err(Error::MipTable("its mip count differs from the new chain"));
            }
            let sizes_at = e.offset + 4 + rel as usize;
            for (mip, level) in levels.iter().enumerate() {
                let slot = data.get_mut(sizes_at + 4 * mip..sizes_at + 4 * mip + 4).ok_or(Error::MipTable("runs past the DATA block"))?;
                slot.copy_from_slice(&(level.len() as u32).to_le_bytes());
            }
        }
        let pixels = levels.iter().rev().flatten().copied().collect();
        self.rebuild_red(self.edit_info_for(filters), data, pixels)
    }

    /// Rebuilds the 32x32 DXT5 thumbnail (extra kind 1) as the compiler does: the smallest mip with both sides at
    /// least 32 (mip 0 when there is none) after the colour space conversion, resampled bilinearly, clamped at the
    /// edges when the texture clamps and wrapped round when it does not; channels no input filled stay 0.
    fn set_thumbnail(&self, data: &mut [u8], recipe: &Recipe, source: &Planes) {
        let Some(e) = self.header().find(ExtraKind::FALLBACK_BITS) else { return };
        let Some(at) = (e.offset + e.size).checked_sub(1024).filter(|at| *at >= e.offset) else { return };
        let Some(slot) = data.get_mut(at..at + 1024) else { return };
        slot.copy_from_slice(&thumbnail(recipe, source));
    }

    /// How the compiler made this texture, read back from the file: its colour space (whether the stored mean colour
    /// is the mean in linear light), its mip filter, its edge mode and the channels no input filled. A YCoCg or DXT1
    /// texture refuses an image that is not opaque.
    fn recipe(&self, image: &Image, limits: Limits, filters: MipFilters) -> Result<Recipe> {
        let h = self.header();
        let ycocg = h.format == Format::DXT5 && self.is_ycocg();
        if (ycocg || h.format == Format::DXT1) && !opaque(image) {
            return Err(if ycocg { Error::YcocgAlpha } else { Error::Dxt1Alpha });
        }
        let mut unfilled = match h.format {
            Format::ATI1N => [false, true, true, true],
            Format::ATI2N => [false, false, true, true],
            _ => [false; 4],
        };
        // Alpha follows the picture; DXT1, YCoCg and an opaque picture over a no-alpha texture keep none.
        let mut dark = false;
        if ycocg || h.format == Format::DXT1 || opaque(image) {
            let thumb = self.extra(ExtraKind::FALLBACK_BITS).and_then(|b| b.get(b.len().checked_sub(1024)?..));
            dark = thumb.is_some_and(no_alpha);
            unfilled[3] |= h.reflectivity[3] == 0.0 && thumb.is_none_or(no_alpha);
        }
        let clamp = h.flags.contains(Flags::CLAMP_S) || h.flags.contains(Flags::CLAMP_T) || h.flags.contains(Flags::CLAMP_U);
        let one = crate::ycocg::names(self.resource(), "Mip None");
        let mut recipe = Recipe { format: h.format, ycocg, linear: false, one, clamp, unfilled, dark, filters };
        if ycocg {
            return Ok(recipe);
        }
        charge_floats(u32::from(h.width), u32::from(h.height), self.mip_filters(), limits)?;
        let Ok(Pixels::Rgba8(old)) = self.decode_with(0, 0, limits).map(|i| i.pixels) else { return Ok(recipe) };
        let (w, hh) = (usize::from(h.width), usize::from(h.height));
        // The stored mean was built with the file's own filters.
        let built = Recipe { filters: self.mip_filters(), ..recipe };
        let off = |linear: bool| {
            let m = generate(&built, Planes::from_rgba8(&old, w, hh, linear), usize::from(h.mip_count), |_, _| ());
            (0..3).filter(|c| !unfilled[*c]).map(|c| (h.reflectivity[c] - m[c]).abs()).fold(0f32, f32::max)
        };
        // Pictures whose two means are equal (only 0 and 255, or near them) tell nothing; stored values are the default.
        recipe.linear = off(true) + 1e-6 < off(false);
        Ok(recipe)
    }

    /// `image` as a new inline PNG that keeps this texture's flags and format; the size field ends at the DATA block,
    /// as in the game's files. With the YCoCg recompress flag the engine keeps no alpha, so the image must be opaque.
    pub fn png_replacement(&self, image: &Image) -> Result<Vec<u8>> {
        let h = self.header();
        if !h.format.is_inline() {
            return Err(Error::Unsupported(h.format));
        }
        if h.flags.contains(Flags::YCOCG_DXT5) && !opaque(image) {
            return Err(Error::YcocgAlpha);
        }
        let (width, height) = dims(image.width, image.height)?;
        inline_file(width, height, h.flags, h.format, &png(image)?, Size::DataEnd)
    }
}

/// A new texture holding `image` as an inline PNG, as today's app writes it: format 16, the size field at the file's
/// length, `flags` as given.
pub fn png_texture(image: &Image, flags: Flags) -> Result<Vec<u8>> {
    let (width, height) = dims(image.width, image.height)?;
    inline_file(width, height, flags, Format::PNG_RGBA8888, &png(image)?, Size::FileLength)
}

/// A new one-channel ATI1N texture (as a material's metalness or mask) from the red channel of `image`, laid out as
/// the game's compiler lays one out: an edit info naming the box mip filter, flags 0, a whole block chain (down to the
/// last mip whose short side is at least 4), the mean colour in red alone and the 32x32 thumbnail. A picture whose
/// short side is under 4 is scaled up by the whole factor that brings it to 4 (both sides, bilinear) and keeps its own
/// size in a kind-3 entry, as the compiler does.
pub fn ati1n_texture(image: &Image) -> Result<Vec<u8>> {
    ati1n_texture_with(image, Limits::default())
}

/// [`ati1n_texture`] with `limits`: `max_bytes` bounds the float pictures the filters hold at once (three
/// of 16 bytes a pixel) of the (scaled-up) size.
pub fn ati1n_texture_with(image: &Image, limits: Limits) -> Result<Vec<u8>> {
    let (width, height) = dims(image.width, image.height)?;
    let rgba = rgba8(image, Format::ATI1N)?;
    let (w, h) = (usize::from(width), usize::from(height));
    // The compiler's minimum size for block formats: both sides times 4 / short side when the short side is under 4.
    let k = 4 / width.min(height).min(4);
    let (cw, ch) = match (width.checked_mul(k), height.checked_mul(k)) {
        (Some(cw), Some(ch)) => (cw, ch),
        _ => return Err(Error::Dimension { width: u32::from(width) * u32::from(k), height: u32::from(height) * u32::from(k) }),
    };
    charge_floats(u32::from(cw), u32::from(ch), MipFilters::BOX, limits)?;
    let red: Vec<u8> = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[0], 0, 0, 0]).collect();
    let source = Planes::from_rgba8(&red, w, h, false);
    let recipe = Recipe {
        format: Format::ATI1N,
        ycocg: false,
        linear: false,
        one: false,
        clamp: false,
        unfilled: [false, true, true, true],
        dark: false,
        filters: MipFilters::BOX,
    };
    let mips = natural_mips(cw, ch, true);
    // A picture under a block is resampled onto the canvas; the mean colour still comes from the picture's mips.
    let canvas = (cw, ch) != (width, height);
    let mean = canvas.then(|| generate(&recipe, source.clone(), 1, |_, _| ()));
    let top = if canvas { source.resize(usize::from(cw), usize::from(ch), false) } else { source };
    let chain = chain_from(&recipe, top, usize::from(mips));
    let mean = mean.unwrap_or(chain.mean);
    let mut extra = vec![(1u32, thumbnail(&recipe, &chain.thumb))];
    if canvas {
        let mut fill = vec![0u8; 128];
        fill[2..4].copy_from_slice(&width.to_le_bytes());
        fill[4..6].copy_from_slice(&height.to_le_bytes());
        extra.push((3, fill));
    }
    let mut data = Vec::new();
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    for v in mean {
        data.extend_from_slice(&v.to_le_bytes());
    }
    for v in [cw, ch, 1] {
        data.extend_from_slice(&v.to_le_bytes());
    }
    data.extend_from_slice(&[Format::ATI1N.0, mips, 0, 0, 0, 0]);
    data.extend_from_slice(&8u32.to_le_bytes());
    data.extend_from_slice(&(extra.len() as u32).to_le_bytes());
    let mut at = 40 + 12 * extra.len();
    for (i, (kind, payload)) in extra.iter().enumerate() {
        data.extend_from_slice(&kind.to_le_bytes());
        data.extend_from_slice(&((at - (40 + 12 * i + 4)) as u32).to_le_bytes());
        data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        at += payload.len();
    }
    for (_, payload) in &extra {
        data.extend_from_slice(payload);
    }
    let mut buf = s2_resource::ResourceBuf::new(1);
    buf.push(s2_resource::FourCC::RED2, edit_info()?).map_err(|e| Error::Inline(e.to_string()))?;
    buf.push(s2_resource::FourCC::DATA, data).map_err(|e| Error::Inline(e.to_string()))?;
    buf.set_tail(chain.levels.iter().rev().flatten().copied().collect::<Vec<u8>>());
    Ok(buf.encode())
}

/// The edit info of a texture the compiler made for a material, as the game's files hold one: no files, the compiler
/// version, the box mip filter and the encode quality, as a child resource; KV3 with LZ4 as theirs.
fn edit_info() -> Result<Vec<u8>> {
    use s2_kv3::{Compression, Document, Guid, Header, Node, Val, Version, WireType};
    let empty = || Node::new(WireType::Array, Val::Array(Vec::new()));
    let specials = crate::mips::specials(&[("Texture Compiler Version", 11, 0), ("Texture Compiler Version Mip Box", 1, 0), ("Texture Encode Quality", 1, 3)]);
    let child = Node::new(WireType::Object, Val::Object(vec![("IsChildResource".into(), crate::mips::number(1))]));
    let root = Node::new(
        WireType::Object,
        Val::Object(vec![
            ("m_InputDependencies".into(), empty()),
            ("m_AdditionalInputDependencies".into(), empty()),
            ("m_ArgumentDependencies".into(), empty()),
            ("m_SpecialDependencies".into(), specials),
            ("m_AdditionalRelatedFiles".into(), empty()),
            ("m_ChildResourceList".into(), empty()),
            ("m_WeakReferenceList".into(), empty()),
            ("m_SearchableUserData".into(), child),
            ("m_SubassetReferences".into(), Node::new(WireType::Null, Val::None)),
            ("m_SubassetDefinitions".into(), Node::new(WireType::Null, Val::None)),
        ]),
    );
    let header = Header { version: Version::V4, format: Guid::GENERIC, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 };
    Document::new(header, root).encode().map_err(|e| Error::Inline(e.to_string()))
}

/// A new texture holding these PNG bytes as they are, laid out as [`png_texture`]; the size is read from the PNG's header.
pub fn png_texture_from(png: &[u8], flags: Flags) -> Result<Vec<u8>> {
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") || png.get(12..16) != Some(b"IHDR") {
        return Err(Error::Inline("not a PNG file".into()));
    }
    let be = |at: usize| png.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes);
    let (Some(w), Some(h)) = (be(16), be(20)) else { return Err(Error::Inline("not a PNG file".into())) };
    let (width, height) = dims(w, h)?;
    inline_file(width, height, flags, Format::PNG_RGBA8888, png, Size::FileLength)
}

/// What the container's size field holds in an inline file.
enum Size {
    /// Today's app: the whole file.
    FileLength,
    /// The game's files: the end of the DATA block, where the loader starts reading the image.
    DataEnd,
}

fn png(image: &Image) -> Result<Vec<u8>> {
    let rgba = rgba8(image, Format::PNG_RGBA8888)?;
    let buf = image::RgbaImage::from_raw(image.width, image.height, rgba.to_vec()).ok_or(Error::PixelKind(Format::PNG_RGBA8888))?;
    let mut png = Vec::new();
    buf.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| Error::Inline(e.to_string()))?;
    Ok(png)
}

/// One DATA block of 48 bytes (the 40-byte header, zero padded) at 32, then the PNG at 80; one mip at the PNG's size.
fn inline_file(width: u16, height: u16, flags: Flags, format: Format, png: &[u8], size: Size) -> Result<Vec<u8>> {
    let total = u32::try_from(80 + png.len()).map_err(|_| Error::Inline("the PNG is too large".into()))?;
    let field = match size {
        Size::FileLength => total,
        Size::DataEnd => 80,
    };
    let mut out = Vec::with_capacity(80 + png.len());
    out.extend_from_slice(&field.to_le_bytes());
    out.extend_from_slice(&[12, 0, 1, 0, 8, 0, 0, 0, 1, 0, 0, 0]);
    out.extend_from_slice(b"DATA");
    out.extend_from_slice(&12u32.to_le_bytes());
    out.extend_from_slice(&48u32.to_le_bytes());
    out.resize(32, 0);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&flags.0.to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&[1, 0, format.0, 1]);
    out.resize(80, 0);
    out.extend_from_slice(png);
    Ok(out)
}

fn dims(width: u32, height: u32) -> Result<(u16, u16)> {
    match (u16::try_from(width), u16::try_from(height)) {
        (Ok(w), Ok(h)) if w > 0 && h > 0 => Ok((w, h)),
        _ => Err(Error::Dimension { width, height }),
    }
}

/// Whether every pixel of an 8-bit image is fully opaque; other pixel kinds are refused elsewhere.
fn opaque(image: &Image) -> bool {
    match &image.pixels {
        Pixels::Rgba8(px) => px.as_chunks::<4>().0.iter().all(|p| p[3] == 255),
        _ => true,
    }
}

fn encodable(f: Format) -> bool {
    matches!(f, Format::RGBA8888 | Format::BGRA8888 | Format::DXT1 | Format::DXT5 | Format::ATI1N | Format::ATI2N | Format::BC7)
}

fn rgba8(image: &Image, format: Format) -> Result<&[u8]> {
    let want = rgba_len(image.width, image.height);
    match &image.pixels {
        Pixels::Rgba8(px) if px.len() == want => Ok(px),
        Pixels::Rgba8(px) => Err(Error::ImageLen { got: px.len(), want }),
        Pixels::Rgba16F(_) => Err(Error::PixelKind(format)),
    }
}

/// One mip in `format`; block formats see the image padded to whole blocks by repeating its last row and column.
fn encode(format: Format, ycocg: bool, rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    if ycocg {
        return encode_ycocg(rgba, w, h);
    }
    match format {
        Format::RGBA8888 => return rgba.to_vec(),
        Format::BGRA8888 => return rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect(),
        _ => {}
    }
    let (px, pw, ph) = pad(rgba, w, h);
    let (pw32, ph32) = (pw as u32, ph as u32);
    match format {
        Format::DXT1 => strips(&px, pw, ph, 8, bc1::compress_blocks_into),
        Format::DXT5 => strips(&px, pw, ph, 16, bc3::compress_blocks_into),
        Format::BC7 => {
            let settings = bc7::alpha_basic_settings();
            strips(&px, pw, ph, 16, |s, o| bc7::compress_blocks_into(&settings, s, o))
        }
        Format::ATI1N => {
            let r: Vec<u8> = px.as_chunks::<4>().0.iter().map(|p| p[0]).collect();
            let mut out = vec![0u8; bc4::calc_output_size(pw32, ph32)];
            bc4::compress_blocks_into(&RSurface { width: pw32, height: ph32, stride: pw32, data: &r }, &mut out);
            out
        }
        _ => {
            let rg: Vec<u8> = px.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1]]).collect();
            let mut out = vec![0u8; bc5::calc_output_size(pw32, ph32)];
            bc5::compress_blocks_into(&RgSurface { width: pw32, height: ph32, stride: pw32 * 2, data: &rg }, &mut out);
            out
        }
    }
}

/// Rows of blocks compressed on every core; blocks do not depend on each other, so the bytes are the same as one call.
fn strips(px: &[u8], pw: usize, ph: usize, block_bytes: usize, compress: impl Fn(&RgbaSurface, &mut [u8]) + Sync) -> Vec<u8> {
    let rows = ph / 4;
    let (row_in, row_out) = (pw * 16, pw / 4 * block_bytes);
    let mut out = vec![0u8; rows * row_out];
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, rows.max(1));
    let per = rows.div_ceil(threads);
    let compress = &compress;
    std::thread::scope(|s| {
        for (o, i) in out.chunks_mut(per * row_out).zip(px.chunks(per * row_in)) {
            s.spawn(move || {
                let surface = RgbaSurface { width: pw as u32, height: (i.len() / (pw * 4)) as u32, stride: pw as u32 * 4, data: i };
                compress(&surface, o);
            });
        }
    });
    out
}

/// DXT5 holding scaled YCoCg, each block converted as the engine converts inline images.
fn encode_ycocg(rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (px, pw, ph) = ycocg_pixels(rgba, w, h);
    let code = |by: usize, bx: usize| u16::from(px[(by * 4 * pw + bx * 4) * 4 + 2] >> 3);
    let codes: Vec<u16> = (0..ph / 4).flat_map(|by| (0..pw / 4).map(move |bx| (by, bx))).map(|(by, bx)| code(by, bx)).collect();
    let mut out = strips(&px, pw, ph, 16, bc3::compress_blocks_into);
    pin_codes(&mut out, &codes);
    out
}

/// Both endpoints of every block keep the block's exact scale code in their 5 blue bits.
fn pin_codes(blocks: &mut [u8], codes: &[u16]) {
    for (b, code) in blocks.as_chunks_mut::<16>().0.iter_mut().zip(codes) {
        for at in [8, 10] {
            let c = (u16::from_le_bytes([b[at], b[at + 1]]) & !31) | code;
            b[at..at + 2].copy_from_slice(&c.to_le_bytes());
        }
    }
}

/// One 4x4 block of RGBA as the engine's scaled YCoCg: Co, Cg, the scale's code in blue, Y in alpha.
fn ycocg_block(rgba: &[u8]) -> [u8; 64] {
    let clamp = |v: i32| v.clamp(0, 255);
    let mut out = [0u8; 64];
    let mut dev = 0;
    for (o, p) in out.as_chunks_mut::<4>().0.iter_mut().zip(rgba.as_chunks::<4>().0) {
        let (r, g, b) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
        let co = clamp(((2 * r - 2 * b + 2) >> 2) + 128);
        let cg = clamp(((2 * g - r - b + 2) >> 2) + 128);
        *o = [co as u8, cg as u8, 0, clamp((r + 2 * g + b + 2) >> 2) as u8];
        dev = dev.max((co - 128).abs()).max((cg - 128).abs());
    }
    let (scale, code) = match dev {
        0..32 => (4, 24),
        32..64 => (2, 8),
        _ => return out,
    };
    for o in out.as_chunks_mut::<4>().0 {
        o[0] = clamp(scale * (i32::from(o[0]) - 128) + 128) as u8;
        o[1] = clamp(scale * (i32::from(o[1]) - 128) + 128) as u8;
        o[2] = code;
    }
    out
}

/// Float pictures (16 bytes a pixel) alive at once while the mips of a `w` x `h` picture are built, counted up with
/// the 8-bit buffers. Box filters hold the picture, its output copy and the next mip: 3. Alpha-weighted or
/// coverage-preserving filters hold the alpha chain, the picture and the dilated copy (about 3.8): 4.
fn float_bytes(w: u32, h: u32, filters: MipFilters) -> u64 {
    let copies = if filters.color == ColorMips::AlphaWeighted || filters.alpha == AlphaMips::PreserveCoverage { 4 } else { 3 };
    u64::from(w) * u64::from(h) * 16 * copies
}

/// Refuses a build whose float pictures would pass the limit, before any of them is allocated.
fn charge_floats(w: u32, h: u32, filters: MipFilters, limits: Limits) -> Result<()> {
    let size = float_bytes(w, h, filters);
    if size > limits.max_bytes as u64 {
        return Err(Error::UnpackedTooLarge { size, max: limits.max_bytes });
    }
    Ok(())
}

/// What decides how a texture's pixels are built.
struct Recipe {
    format: Format,
    ycocg: bool,
    /// Colour filtered in linear light: the texture was compiled as sRGB.
    linear: bool,
    /// No mip filter ("Mip None"): the mean colour is taken from mip 0.
    one: bool,
    clamp: bool,
    unfilled: [bool; 4],
    /// A DXT1 or YCoCg original's thumbnail alpha is 0 everywhere.
    dark: bool,
    filters: MipFilters,
}

impl Recipe {
    /// Sets the channels no input filled to the compiler's clear colour, 0.
    fn clear(&self, p: &mut [f32; 4]) {
        for (v, off) in p.iter_mut().zip(self.unfilled) {
            if off {
                *v = 0.0;
            }
        }
    }
}

/// Every mip encoded, the thumbnail's source (the smallest mip with both sides at least 32, or mip 0, after the colour
/// space conversion) and the mean colour of the smallest generated mip.
struct Chain {
    levels: Vec<Vec<u8>>,
    thumb: Planes,
    mean: [f32; 4],
}

/// `mips` mips from `top`, each the one above it filtered as the compiler filters, then down to 1x1 for the mean colour.
fn chain(recipe: &Recipe, top: &[u8], width: usize, height: usize, mips: usize) -> Chain {
    chain_from(recipe, Planes::from_rgba8(top, width, height, recipe.linear), mips)
}

/// [`chain`] from a picture already in floats.
fn chain_from(recipe: &Recipe, top: Planes, mips: usize) -> Chain {
    let mut levels = Vec::with_capacity(mips);
    // The thumbnail's source is the smallest mip with both sides at least 32, else mip 0; only that one is kept.
    let (mut w, mut h, mut chosen) = (top.w, top.h, 0);
    for mip in 1..mips {
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
        if w >= 32 && h >= 32 {
            chosen = mip;
        }
    }
    let mut thumb = (mips == 0).then(|| top.clone().into_output(recipe.linear));
    let mean = generate(recipe, top, mips, |mip, mut p| {
        if recipe.linear {
            p = std::borrow::Cow::Owned(p.into_owned().into_output(true));
        }
        levels.push(encode(recipe.format, recipe.ycocg, &p.to_rgba8(), p.w, p.h));
        if mip == chosen {
            thumb = Some(p.into_owned());
        }
    });
    let thumb = thumb.unwrap_or_else(|| Planes { w: 1, h: 1, px: vec![[0.0; 4]] });
    Chain { levels, thumb, mean }
}

/// The compiler's mip filters run from `top` down to 1x1. Each of the first `mips` mips goes to `each` before the
/// colour space conversion; the mean colour of the smallest generated mip (of mip 0 for a one-mip texture with no mip
/// filter) comes back with its unfilled channels cleared. Alpha-weighted colour keeps its own alpha for the weights
/// and is dilated into clear texels at every mip; the alpha of the output comes from its own chain.
fn generate(recipe: &Recipe, top: Planes, mips: usize, mut each: impl FnMut(usize, Cow<'_, Planes>)) -> [f32; 4] {
    let weighted = recipe.filters.color == ColorMips::AlphaWeighted;
    let preserve = recipe.filters.alpha == AlphaMips::PreserveCoverage;
    let target = if preserve { top.coverage(1.0) } else { 0.0 };
    let mut alpha = (weighted || preserve).then(|| top.clone());
    let mut color = top;
    let mut mip = 0;
    loop {
        let out = if weighted || alpha.is_some() {
            let mut out = color.clone();
            if weighted {
                out.dilate(2);
            }
            if let Some(a) = &alpha {
                for (o, p) in out.px.iter_mut().zip(&a.px) {
                    o[3] = p[3];
                }
            }
            Cow::Owned(out)
        } else {
            Cow::Borrowed(&color)
        };
        let smallest = color.w == 1 && color.h == 1;
        let last = (recipe.one && mips <= 1) || (smallest && mip + 1 >= mips);
        let mean = last.then(|| {
            let mut m = out.mean();
            recipe.clear(&mut m);
            m
        });
        // The copy goes away before the next mip is built.
        if mip < mips {
            each(mip, out);
        } else {
            drop(out);
        }
        if let Some(m) = mean {
            return m;
        }
        color = if weighted { color.quarter_alpha_weighted() } else { color.quarter() };
        alpha = alpha.map(|a| if preserve { a.quarter_preserving(target) } else { a.quarter() });
        mip += 1;
    }
}

/// Alpha-weighted and coverage-preserving mips need power-of-two sides.
fn power_of_two(filters: MipFilters, width: u16, height: u16) -> Result<()> {
    if filters.is_box() || (width.is_power_of_two() && height.is_power_of_two()) {
        Ok(())
    } else {
        Err(Error::MipFilterSize { width, height })
    }
}

/// The 32x32 DXT5 thumbnail of `source`, its unfilled channels at 0.
fn thumbnail(recipe: &Recipe, source: &Planes) -> Vec<u8> {
    let mut small = source.resize32(recipe.clamp);
    for p in &mut small.px {
        recipe.clear(p);
        if recipe.dark {
            p[3] = 0.0;
        }
    }
    let px = small.to_rgba8();
    if recipe.ycocg {
        encode_ycocg(&px, 32, 32)
    } else {
        strips(&px, 32, 32, 16, bc3::compress_blocks_into)
    }
}

/// Mips of a block-format chain down to the last whose short side is at least 4.
fn natural_mips(w: u16, h: u16, block: bool) -> u8 {
    let mut n = 1;
    let (mut short, mut long) = (w.min(h), w.max(h));
    while if block { short / 2 >= 4 } else { long > 1 } {
        (short, long) = (short / 2, long / 2);
        n += 1;
    }
    n
}

/// Mips for a resize to `width` x `height`, the chain ending as the original's ends.
fn chain_len(h: &Header, width: u16, height: u16) -> u8 {
    let block = h.format.block_bytes().is_some();
    // Block formats stop before the short side drops under 4, others at 1x1.
    let natural = |w: u16, hh: u16| natural_mips(w, hh, block);
    let full = natural(width, height);
    // An original whose one mip is all its size allows, a 4x4 block texture, had a whole chain.
    if h.mip_count >= natural(h.width, h.height) {
        return full;
    }
    if h.mip_count <= 1 {
        return 1;
    }
    // A chain cut short keeps its smallest long side.
    let floor = (h.width.max(h.height) >> (h.mip_count - 1)).max(1);
    let mut n = 1;
    while n < full && width.max(height) >> n >= floor {
        n += 1;
    }
    n
}

/// Writes the mean colour into the header; a YCoCg texture holds the mean of its converted mip 0.
fn set_reflectivity(data: &mut [u8], recipe: &Recipe, top: &[u8], w: usize, h: usize, mean: [f32; 4]) {
    let mean = if recipe.ycocg {
        // The padding left out.
        let (px, pw, _) = ycocg_pixels(top, w, h);
        let rows: Vec<u8> = (0..h).flat_map(|y| px[y * pw * 4..(y * pw + w) * 4].iter().copied()).collect();
        Planes::from_rgba8(&rows, w, h, false).mean()
    } else {
        mean
    };
    for (c, v) in mean.iter().enumerate() {
        data[4 + 4 * c..8 + 4 * c].copy_from_slice(&v.to_le_bytes());
    }
}

/// The image grown to whole blocks and converted block by block to scaled YCoCg.
fn ycocg_pixels(rgba: &[u8], w: usize, h: usize) -> (Vec<u8>, usize, usize) {
    let (mut px, pw, ph) = pad(rgba, w, h);
    for by in (0..ph).step_by(4) {
        for bx in (0..pw).step_by(4) {
            let mut block = [0u8; 64];
            for y in 0..4 {
                let at = ((by + y) * pw + bx) * 4;
                block[y * 16..y * 16 + 16].copy_from_slice(&px[at..at + 16]);
            }
            let done = ycocg_block(&block);
            for y in 0..4 {
                let at = ((by + y) * pw + bx) * 4;
                px[at..at + 16].copy_from_slice(&done[y * 16..y * 16 + 16]);
            }
        }
    }
    (px, pw, ph)
}

/// Whether every pixel of a DXT5 thumbnail has alpha 0.
fn no_alpha(dxt5: &[u8]) -> bool {
    let mut px = [0u8; 64];
    dxt5.as_chunks::<16>().0.iter().all(|b| {
        bcdec_rs::bc3(b, &mut px, 16);
        px.as_chunks::<4>().0.iter().all(|p| p[3] == 0)
    })
}

/// The image grown to whole 4x4 blocks by repeating the last column and row.
fn pad(rgba: &[u8], w: usize, h: usize) -> (Vec<u8>, usize, usize) {
    let (pw, ph) = (w.div_ceil(4) * 4, h.div_ceil(4) * 4);
    if (pw, ph) == (w, h) {
        return (rgba.to_vec(), w, h);
    }
    let mut out = Vec::with_capacity(pw * ph * 4);
    for y in 0..ph {
        let row = &rgba[y.min(h - 1) * w * 4..][..w * 4];
        out.extend_from_slice(row);
        for _ in w..pw {
            out.extend_from_slice(&row[(w - 1) * 4..]);
        }
    }
    (out, pw, ph)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{lz4, mip_table, ramp, zstd, Tex};
    use crate::Compression;

    fn solid(w: u32, h: u32, p: [u8; 4]) -> Image {
        Image::rgba8(w, h, p.repeat((w * h) as usize)).unwrap()
    }

    #[test]
    fn replacing_a_layer_rebuilds_its_mips_and_keeps_the_rest() {
        // RGBA8888 2x2, 2 mips, an array of 2 layers: mip 1 (2 x 4 bytes) then mip 0 (2 x 16 bytes).
        let mut t = Tex::new(4, 2, 2, 2);
        (t.flags, t.depth) = (Flags::ARRAY.0, 2);
        let px = ramp(8 + 32, 0);
        let f = t.file(&px);
        let image = Image::rgba8(2, 2, vec![0, 10, 20, 255, 1, 11, 21, 255, 2, 12, 22, 0, 3, 13, 23, 0]).unwrap();
        let out = Texture::parse(&f).unwrap().replace(1, &image).unwrap();
        let back = Texture::parse(&out).unwrap();
        assert_eq!(back.data(), &t.data()[..]);
        let Pixels::Rgba8(p) = &image.pixels else { unreachable!() };
        assert_eq!(&back.layer(0, 1).unwrap()[..], &p[..]);
        assert_eq!(&back.layer(0, 0).unwrap()[..], &px[8..24]);
        // The rounded mean of the four pixels: (0+1+2+3+2)/4, ... (255+255+0+0+2)/4.
        assert_eq!(&back.layer(1, 1).unwrap()[..], &[2, 12, 22, 128]);
        assert_eq!(&back.layer(1, 0).unwrap()[..], &px[..4]);
    }

    #[test]
    fn replace_is_bound_by_the_limit_on_all_mips_together() {
        // A 64x64 RGBA8888 array of 1024 layers with two mips of zeros: 16 MiB and 4 MiB raw from a few KB stored.
        let (r0, r1) = (64 * 64 * 4 * 1024, 32 * 32 * 4 * 1024);
        let (p0, p1) = (zstd(&vec![0u8; r0]), zstd(&vec![0u8; r1]));
        let mut t = Tex::new(4, 64, 64, 2);
        (t.flags, t.depth) = (Flags::ARRAY.0, 1024);
        t.extra = vec![(4, mip_table(2, &[p0.len() as u32, p1.len() as u32]))];
        let f = t.file(&[&p1[..], &p0].concat());
        let tex = Texture::parse(&f).unwrap();
        let image = solid(64, 64, [1, 2, 3, 4]);
        // Each mip fits under 17 MiB, together they do not.
        let got = tex.replace_with(0, &image, Limits::new(17 << 20)).map(|v| v.len());
        assert!(matches!(got, Err(Error::UnpackedTooLarge { size, max }) if size == (r0 + r1) as u64 && max == 17 << 20), "{got:?}");
        assert!(tex.replace_with(0, &image, Limits::new(r0 + r1)).is_ok());
    }

    #[test]
    fn block_formats_survive_a_round_trip_down_to_one_pixel() {
        for format in [Format::DXT1, Format::DXT5, Format::BC7] {
            let t = Tex::new(format.0, 8, 8, 4);
            let size: usize = [8, 4, 2, 1].iter().map(|&s: &u16| format.face_bytes(s, s).unwrap() as usize).sum();
            let f = t.file(&vec![0; size]);
            let out = Texture::parse(&f).unwrap().replace(0, &solid(8, 8, [255, 0, 0, 255])).unwrap();
            let back = Texture::parse(&out).unwrap();
            assert_eq!(back.pixels().len(), size);
            for mip in 0..4 {
                let Pixels::Rgba8(p) = back.decode(mip, 0).unwrap().pixels else { unreachable!() };
                assert!(p.as_chunks::<4>().0.iter().all(|x| *x == [255, 0, 0, 255]), "{format} mip {mip}");
            }
        }
    }

    #[test]
    fn compressed_mips_are_written_raw_with_raw_sizes() {
        let mut t = Tex::new(4, 16, 16, 2);
        let m0 = lz4(&[5; 1024]);
        t.extra = vec![(4, mip_table(1, &[m0.len() as u32, 256]))];
        let f = t.file(&[&ramp(256, 3)[..], &m0].concat());
        let out = Texture::parse(&f).unwrap().replace(0, &solid(16, 16, [9, 8, 7, 6])).unwrap();
        let back = Texture::parse(&out).unwrap();
        let l = back.layout().unwrap();
        assert!(l.levels.iter().all(|v| v.compression == Compression::None));
        assert_eq!(&back.data()[64..68], &1024u32.to_le_bytes());
        assert_eq!(&back.mip(0).unwrap()[..], &[9, 8, 7, 6].repeat(256)[..]);
    }

    #[test]
    fn resizing_sets_the_size_the_mip_count_and_the_fill_size() {
        let mut t = Tex::new(28, 16, 8, 5);
        t.extra = vec![(3, vec![0, 0, 16, 0, 8, 0])];
        let f = t.file(&vec![0; 512 + 128 + 32 + 8 + 4]);
        let out = Texture::parse(&f).unwrap().resize(&solid(6, 3, [1, 2, 3, 4])).unwrap();
        let back = Texture::parse(&out).unwrap();
        let h = back.header();
        assert_eq!((h.width, h.height, h.mip_count, back.fill_size()), (6, 3, 3, Some((6, 3))));
        assert_eq!(back.pixels().len(), 4 + 3 * 4 + 6 * 3 * 4);
        let bc = Tex::new(1, 16, 16, 3);
        let f = bc.file(&[0; 168]);
        let out = Texture::parse(&f).unwrap().resize(&solid(16, 16, [0, 0, 0, 255])).unwrap();
        assert_eq!(Texture::parse(&out).unwrap().header().mip_count, 3);
        let mut packed = Tex::new(4, 2, 2, 2);
        packed.extra = vec![(4, mip_table(1, &[16, 4]))];
        let f = packed.file(&[0; 20]);
        assert!(matches!(Texture::parse(&f).unwrap().resize(&solid(4, 4, [0; 4])), Err(Error::MipTable(_))));
        // A depth without the array or volume flag is not a layer count.
        let mut deep = Tex::new(4, 2, 2, 2);
        deep.depth = 5;
        let f = deep.file(&[0; 20]);
        let out = Texture::parse(&f).unwrap().resize(&solid(4, 4, [0; 4])).unwrap();
        assert_eq!(Texture::parse(&out).unwrap().pixels().len(), 4 * 4 * 4 + 2 * 2 * 4 + 4);
    }

    #[test]
    fn a_png_texture_has_one_data_block_and_the_png_after_it() {
        let image = Image::rgba8(3, 2, vec![10, 20, 30, 0, 1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 1, 1, 1, 255, 2, 2, 2, 255]).unwrap();
        let f = png_texture(&image, Flags(0x08)).unwrap();
        assert_eq!(&f[..4], &(f.len() as u32).to_le_bytes());
        assert_eq!(&f[4..32], b"\x0c\0\x01\0\x08\0\0\0\x01\0\0\0DATA\x0c\0\0\0\x30\0\0\0\0\0\0\0");
        let tex = Texture::parse(&f).unwrap();
        let h = tex.header();
        assert_eq!((h.flags, h.width, h.height, h.depth, h.format, h.mip_count, h.extra.len()), (Flags::NO_LOD, 3, 2, 1, Format::PNG_RGBA8888, 1, 0));
        assert_eq!((tex.data().len(), &tex.pixels()[..8]), (48, &b"\x89PNG\r\n\x1a\n"[..]));
        assert_eq!(png_texture_from(tex.pixels(), Flags(0x08)).unwrap(), f);
        assert!(matches!(png_texture_from(b"GIF89a", Flags(0)), Err(Error::Inline(_))));
    }

    #[test]
    fn a_png_replacement_keeps_the_flags_and_the_format() {
        let image = solid(3, 2, [1, 2, 3, 255]);
        // A PNG_RGBA8888 original: only the size field differs from today's file with the same flags.
        let mut t = Tex::new(16, 8, 8, 1);
        t.flags = 0x0088;
        let f = t.file(b"\x89PNG\r\n\x1a\n");
        let out = Texture::parse(&f).unwrap().png_replacement(&image).unwrap();
        let today = png_texture(&image, Flags(0x0088)).unwrap();
        assert_eq!((&out[..4], &out[4..]), (&80u32.to_le_bytes()[..], &today[4..]));
        let back = Texture::parse(&out).unwrap();
        assert_eq!((back.resource().header().size, back.pixels()), (80, Texture::parse(&today).unwrap().pixels()));
        // A PNG_DXT5 original keeps its format and the request for the YCoCg recompress.
        (t.format, t.flags) = (18, 0x0108);
        let f = t.file(b"\x89PNG\r\n\x1a\n");
        let back = Texture::parse(&f).unwrap().png_replacement(&image).unwrap();
        let h = Texture::parse(&back).unwrap().header().clone();
        assert_eq!((h.flags, h.format, h.width, h.height, h.mip_count), (Flags(0x0108), Format::PNG_DXT5, 3, 2, 1));
        let f = Tex::new(4, 2, 2, 1).file(&[0; 16]);
        assert!(matches!(Texture::parse(&f).unwrap().png_replacement(&image), Err(Error::Unsupported(Format::RGBA8888))));
    }

    #[test]
    fn an_image_whose_size_overflows_is_refused() {
        let huge = Image { width: 1 << 31, height: 1 << 31, pixels: Pixels::Rgba8(Vec::new()) };
        assert!(matches!(png(&huge), Err(Error::ImageLen { got: 0, .. })));
    }

    fn marked(t: &Tex, px: &[u8]) -> Vec<u8> {
        crate::testutil::file_with(&[(s2_resource::FourCC::REDI, b"Image YCoCg Conversion".to_vec())], &t.data(), px)
    }

    #[test]
    fn ycocg_blocks_follow_the_engine_conversion() {
        // Far from grey: scale 1, blue 0; near grey: scale 4, blue 24.
        let px = [200u8, 100, 50, 255].repeat(16);
        assert_eq!(&ycocg_block(&px)[..4], &[203, 116, 0, 113]);
        let px = [130u8, 128, 126, 255].repeat(16);
        assert_eq!(&ycocg_block(&px)[..4], &[136, 128, 24, 128]);
        // A deviation of 40 picks scale 2.
        let px = [208u8, 128, 128, 255].repeat(16);
        assert_eq!(&ycocg_block(&px)[..4], &[208, 88, 8, 148]);
        // Before block compression the decoder's inverse gives every pixel back within 2.
        let px: Vec<u8> = (0..64u32).map(|i| (i * 97 % 256) as u8).collect();
        let mut back = ycocg_block(&px).to_vec();
        crate::decode::ycocg_to_rgb(&mut back);
        for (a, b) in back.as_chunks::<4>().0.iter().zip(px.as_chunks::<4>().0) {
            assert!((0..3).all(|c| a[c].abs_diff(b[c]) <= 2), "{a:?} {b:?}");
        }
    }

    #[test]
    fn a_ycocg_texture_is_written_as_ycocg_and_reads_back() {
        let t = Tex::new(2, 8, 8, 2);
        let f = marked(&t, &[0; 16 * 4 + 16]);
        let px: Vec<u8> = (0..64u32).flat_map(|i| [(i % 8 * 9 + 40) as u8, (i / 8 * 7 + 90) as u8, (i % 8 * 5 + i / 8 * 4 + 20) as u8, 255]).collect();
        let image = Image::rgba8(8, 8, px.clone()).unwrap();
        let out = Texture::parse(&f).unwrap().replace(0, &image).unwrap();
        let back = Texture::parse(&out).unwrap();
        assert!(back.is_ycocg());
        let Pixels::Rgba8(got) = back.decode(0, 0).unwrap().pixels else { unreachable!() };
        let worst = got.iter().zip(&px).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        let mean = got.iter().zip(&px).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / px.len() as f64;
        assert!(worst <= 12 && mean < 4.0, "worst {worst} mean {mean}");
        // Both colour endpoints of every block carry the same scale.
        for b in back.mip(0).unwrap().as_chunks::<16>().0.iter().chain(back.mip(1).unwrap().as_chunks::<16>().0) {
            let (c0, c1) = (u16::from_le_bytes([b[8], b[9]]) & 31, u16::from_le_bytes([b[10], b[11]]) & 31);
            assert!(c0 == c1 && matches!(c0, 0 | 1 | 3), "{c0} {c1}");
        }
    }

    #[test]
    fn a_dxt1_texture_and_an_inline_ycocg_image_take_only_opaque_images() {
        let f = Tex::new(1, 4, 4, 1).file(&[0; 8]);
        let tex = Texture::parse(&f).unwrap();
        assert!(matches!(tex.replace(0, &solid(4, 4, [9, 9, 9, 254])), Err(Error::Dxt1Alpha)));
        assert!(matches!(tex.resize(&solid(8, 8, [9, 9, 9, 0])), Err(Error::Dxt1Alpha)));
        assert!(tex.replace(0, &solid(4, 4, [9, 9, 9, 255])).is_ok());
        // The engine recompresses a PNG_DXT5 image to YCoCg DXT5, whose alpha holds the brightness.
        let mut t = Tex::new(18, 8, 8, 1);
        t.flags = 0x0108;
        let f = t.file(b"\x89PNG\r\n\x1a\n");
        let tex = Texture::parse(&f).unwrap();
        assert!(matches!(tex.png_replacement(&solid(3, 2, [1, 2, 3, 0])), Err(Error::YcocgAlpha)));
        assert!(tex.png_replacement(&solid(3, 2, [1, 2, 3, 255])).is_ok());
        (t.format, t.flags) = (16, 0x0088);
        let f = t.file(b"\x89PNG\r\n\x1a\n");
        assert!(Texture::parse(&f).unwrap().png_replacement(&solid(3, 2, [1, 2, 3, 0])).is_ok());
    }

    #[test]
    fn a_ycocg_texture_has_no_alpha_to_replace() {
        let f = marked(&Tex::new(2, 4, 4, 1), &[0; 16]);
        let tex = Texture::parse(&f).unwrap();
        assert!(matches!(tex.replace(0, &solid(4, 4, [9, 9, 9, 128])), Err(Error::YcocgAlpha)));
        assert!(matches!(tex.resize(&solid(8, 8, [9, 9, 9, 0])), Err(Error::YcocgAlpha)));
        assert!(tex.replace(0, &solid(4, 4, [9, 9, 9, 255])).is_ok());
    }

    #[test]
    fn ycocg_scale_changes_at_a_deviation_of_32_and_64() {
        // Red above grey by x: Co deviates by (2x+2)>>2.
        let blue = |x: u8| ycocg_block(&[100 + x, 100, 100, 255].repeat(16))[2];
        assert_eq!([blue(62), blue(64), blue(126), blue(128)], [24, 8, 8, 0]);
    }

    #[test]
    fn both_endpoints_take_the_blocks_scale_code() {
        // Blue bits become the block's code; the other bits stay.
        let mut out = [0u8; 32];
        out[8..10].copy_from_slice(&0xABC5u16.to_le_bytes());
        out[10..12].copy_from_slice(&0x1237u16.to_le_bytes());
        out[24..26].copy_from_slice(&0xFFFFu16.to_le_bytes());
        pin_codes(&mut out, &[3, 1]);
        let at = |o: usize| u16::from_le_bytes([out[o], out[o + 1]]);
        assert_eq!([at(8), at(10), at(24), at(26)], [0xABC3, 0x1223, 0xFFE1, 1]);
    }

    // The thumbnail of a written file as RGBA.
    fn thumb(file: &[u8]) -> Vec<u8> {
        let tex = Texture::parse(file).unwrap();
        let bytes = tex.extra(ExtraKind::FALLBACK_BITS).unwrap();
        let mut out = vec![0u8; 32 * 32 * 4];
        for (i, b) in bytes.as_chunks::<16>().0.iter().enumerate() {
            let at = (i / 8 * 4 * 32 + i % 8 * 4) * 4;
            bcdec_rs::bc3(b, &mut out[at..], 32 * 4);
        }
        out
    }

    fn near(px: &[u8], want: [u8; 4], tol: u8) -> bool {
        px.as_chunks::<4>().0.iter().all(|p| (0..4).all(|c| p[c].abs_diff(want[c]) <= tol))
    }

    // A DXT5 thumbnail whose alpha is 255 (both alpha endpoints 255) and colour black.
    fn opaque_thumb() -> Vec<u8> {
        [255u8, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].repeat(64)
    }

    #[test]
    fn replace_and_resize_rebuild_the_thumbnail_of_the_first_layer() {
        let mut t = Tex::new(4, 16, 16, 1);
        (t.flags, t.depth) = (Flags::ARRAY.0, 2);
        t.extra = vec![(1, opaque_thumb())];
        let f = t.file(&[0; 2 * 1024]);
        let tex = Texture::parse(&f).unwrap();
        let out = tex.replace(0, &solid(16, 16, [200, 100, 50, 255])).unwrap();
        assert!(near(&thumb(&out), [200, 100, 50, 255], 4));
        // Another layer leaves it alone.
        let out = tex.replace(1, &solid(16, 16, [200, 100, 50, 255])).unwrap();
        assert_eq!(Texture::parse(&out).unwrap().extra(ExtraKind::FALLBACK_BITS), Some(&opaque_thumb()[..]));
        let mut t = Tex::new(28, 16, 16, 1);
        t.extra = vec![(1, opaque_thumb())];
        let f = t.file(&[0; 1024]);
        let out = Texture::parse(&f).unwrap().resize(&solid(64, 8, [10, 250, 90, 255])).unwrap();
        assert!(near(&thumb(&out), [10, 250, 90, 255], 4));
    }

    #[test]
    fn the_thumbnail_comes_from_the_smallest_mip_of_at_least_32() {
        // One white pixel per 4x4 block: mip 2 is flat at 16, a resample of mip 0 would miss the white ones.
        let mut t = Tex::new(28, 128, 128, 3);
        t.extra = vec![(1, opaque_thumb())];
        let f = t.file(&vec![0; (128 * 128 + 64 * 64 + 32 * 32) * 4]);
        let px: Vec<u8> = (0..128 * 128).flat_map(|i| if i % 4 == 0 && i / 128 % 4 == 0 { [255; 4] } else { [0, 0, 0, 255] }).collect();
        let out = Texture::parse(&f).unwrap().replace(0, &Image::rgba8(128, 128, px).unwrap()).unwrap();
        assert!(near(&thumb(&out), [16, 16, 16, 255], 3));
    }

    #[test]
    fn a_dxt5_thumbnail_is_its_own_32x32_mip() {
        let mut t = Tex::new(2, 64, 64, 2);
        t.extra = vec![(1, opaque_thumb())];
        let f = t.file(&[0; 1024 + 4096]);
        let px: Vec<u8> = (0..64 * 64u32).flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 7, (i % 3 * 100) as u8]).collect();
        let out = Texture::parse(&f).unwrap().replace(0, &Image::rgba8(64, 64, px).unwrap()).unwrap();
        let back = Texture::parse(&out).unwrap();
        assert_eq!(back.extra(ExtraKind::FALLBACK_BITS), Some(&back.mip(1).unwrap()[..]));
    }

    #[test]
    fn thumbnails_keep_only_the_channels_the_format_has() {
        let image = solid(8, 8, [200, 100, 50, 255]);
        for (format, want) in [(27, [200, 0, 0, 0]), (21, [200, 100, 0, 0])] {
            let mut t = Tex::new(format, 8, 8, 1);
            t.extra = vec![(1, opaque_thumb())];
            let f = t.file(&vec![0; Format(format).face_bytes(8, 8).unwrap() as usize]);
            let out = Texture::parse(&f).unwrap().replace(0, &image).unwrap();
            assert!(near(&thumb(&out), want, 4), "{format}");
        }
        // A DXT1 thumbnail and mean colour the compiler left without alpha keep none: DXT1 holds no alpha to follow.
        let mut t = Tex::new(1, 8, 8, 1);
        t.extra = vec![(1, vec![0; 1024])];
        t.reflectivity[3] = 0.0;
        let out = Texture::parse(&t.file(&[0; 32])).unwrap().replace(0, &image).unwrap();
        assert!(near(&thumb(&out), [200, 100, 50, 0], 4));
        assert_eq!(reflectivity(&out)[3], 0.0);
    }

    #[test]
    fn a_dxt1_thumbnail_left_without_alpha_keeps_none_whatever_the_mean_colour() {
        let mut t = Tex::new(1, 8, 8, 1);
        t.extra = vec![(1, vec![0; 1024])];
        let out = Texture::parse(&t.file(&[0; 32])).unwrap().replace(0, &solid(8, 8, [200, 100, 50, 255])).unwrap();
        assert!(near(&thumb(&out), [200, 100, 50, 0], 4));
        assert_eq!(reflectivity(&out)[3], 1.0);
    }

    #[test]
    fn a_new_alpha_reaches_the_thumbnail_and_mean_colour_of_a_texture_that_had_none() {
        // BC7 compiled with no alpha input: alpha 0 in the thumbnail and the mean colour.
        let mut t = Tex::new(20, 8, 8, 2);
        t.extra = vec![(1, vec![0; 1024])];
        t.reflectivity[3] = 0.0;
        let f = crate::testutil::named_file(&t, &["Box"], &[0; 80]);
        // The left half cut out.
        let px: Vec<u8> = (0..64).flat_map(|i| [200, 100, 50, if i % 8 < 4 { 0 } else { 255 }]).collect();
        let out = Texture::parse(&f).unwrap().replace_filtered(0, &Image::rgba8(8, 8, px).unwrap(), MipFilters::ALPHA_TEST).unwrap();
        let th = thumb(&out);
        let a = |x: usize, y: usize| th[(y * 32 + x) * 4 + 3];
        assert_eq!((a(4, 10), a(20, 10)), (0, 255));
        let m = reflectivity(&out)[3];
        assert!((m - 0.5).abs() < 0.1, "{m}");
        // One alpha under 255 is enough to bring alpha.
        let mut px = vec![255; 8 * 8 * 4];
        px[3] = 254;
        let out = Texture::parse(&f).unwrap().replace(0, &Image::rgba8(8, 8, px).unwrap()).unwrap();
        assert_eq!(thumb(&out).as_chunks::<4>().0.iter().map(|p| p[3]).min(), Some(254));
        assert!(reflectivity(&out)[3] > 0.99);
    }

    #[test]
    fn an_opaque_picture_keeps_the_no_alpha_state_of_the_original() {
        // No alpha input: the compiler writes alpha 0 in both for a new opaque source too.
        let mut t = Tex::new(20, 8, 8, 2);
        t.extra = vec![(1, vec![0; 1024])];
        t.reflectivity[3] = 0.0;
        let f = crate::testutil::named_file(&t, &["Box"], &[0; 80]);
        let out = Texture::parse(&f).unwrap().replace(0, &solid(8, 8, [200, 100, 50, 255])).unwrap();
        assert!(thumb(&out).as_chunks::<4>().0.iter().all(|p| p[3] == 0));
        assert_eq!(reflectivity(&out)[3], 0.0);
        // An original that had an alpha input (made here by a translucent picture) keeps filling it.
        let px: Vec<u8> = (0..64).flat_map(|i| [200, 100, 50, if i % 8 < 4 { 0 } else { 255 }]).collect();
        let f = Texture::parse(&f).unwrap().replace(0, &Image::rgba8(8, 8, px).unwrap()).unwrap();
        let out = Texture::parse(&f).unwrap().replace(0, &solid(8, 8, [200, 100, 50, 255])).unwrap();
        assert_eq!(thumb(&out).as_chunks::<4>().0.iter().map(|p| p[3]).min(), Some(255));
        assert_eq!(reflectivity(&out)[3], 1.0);
    }

    #[test]
    fn a_ycocg_thumbnail_is_ycocg() {
        let mut t = Tex::new(2, 8, 8, 1);
        t.extra = vec![(1, opaque_thumb())];
        let f = marked(&t, &[0; 64]);
        let out = Texture::parse(&f).unwrap().replace(0, &solid(8, 8, [180, 120, 60, 255])).unwrap();
        let mut px = thumb(&out);
        crate::decode::ycocg_to_rgb(&mut px);
        assert!(near(&px, [180, 120, 60, 255], 6));
    }

    #[test]
    fn a_thumbnail_entry_shorter_than_a_thumbnail_is_kept() {
        let mut t = Tex::new(4, 2, 2, 1);
        t.extra = vec![(1, vec![7; 16])];
        let out = Texture::parse(&t.file(&[0; 16])).unwrap().replace(0, &solid(2, 2, [1, 2, 3, 4])).unwrap();
        assert_eq!(Texture::parse(&out).unwrap().extra(ExtraKind::FALLBACK_BITS), Some(&[7u8; 16][..]));
    }

    fn reflectivity(file: &[u8]) -> [f32; 4] {
        Texture::parse(file).unwrap().header().reflectivity
    }

    fn close(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.005)
    }

    // RGBA8888 2x2 with 2 mips whose reflectivity is (0.5, 0.25, 0.125, 1) and whose pixels are all `px`.
    fn uniform(px: [u8; 4]) -> Vec<u8> {
        Tex::new(4, 2, 2, 2).file(&px.repeat(5))
    }

    #[test]
    fn a_texture_whose_mean_colour_is_linear_is_filtered_in_linear_light() {
        let checker = Image::rgba8(2, 2, [[0, 0, 0, 255], [255, 255, 255, 255], [255, 255, 255, 255], [0, 0, 0, 255]].concat()).unwrap();
        // (188, 137, 99) averages to the stored reflectivity in linear light, (128, 64, 32) as stored.
        let linear = Texture::parse(&uniform([188, 137, 99, 255])).unwrap().replace(0, &checker).unwrap();
        assert_eq!(&Texture::parse(&linear).unwrap().mip(1).unwrap()[..], &[188, 188, 188, 255]);
        let gamma = Texture::parse(&uniform([128, 64, 32, 255])).unwrap().replace(0, &checker).unwrap();
        assert_eq!(&Texture::parse(&gamma).unwrap().mip(1).unwrap()[..], &[128, 128, 128, 255]);
    }

    #[test]
    fn the_colour_space_is_read_with_the_filters_the_file_was_built_with() {
        // A box-built mean over nearly clear texels; weighed by alpha it would read as sRGB.
        let mut t = Tex::new(4, 2, 2, 2);
        t.reflectivity = [128.0 / 255.0 / 4.0, 128.0 / 255.0 / 4.0, 128.0 / 255.0 / 4.0, 1.0];
        let f = t.file(&[[0; 4], [128, 128, 128, 255], [0, 0, 0, 1], [0, 0, 0, 1], [0, 0, 0, 1]].concat());
        let checker = Image::rgba8(2, 2, [[0, 0, 0, 255], [255, 255, 255, 255], [255, 255, 255, 255], [0, 0, 0, 255]].concat()).unwrap();
        let out = Texture::parse(&f).unwrap().replace_filtered(0, &checker, MipFilters::ALPHA_TEST).unwrap();
        assert_eq!(&Texture::parse(&out).unwrap().mip(1).unwrap()[..], &[128, 128, 128, 255]);
    }

    #[test]
    fn the_reflectivity_is_the_mean_of_the_new_picture() {
        let grey = solid(2, 2, [128, 128, 128, 64]);
        let linear = Texture::parse(&uniform([188, 137, 99, 255])).unwrap().replace(0, &grey).unwrap();
        assert!(close(reflectivity(&linear), [0.2158, 0.2158, 0.2158, 0.251]), "{:?}", reflectivity(&linear));
        let gamma = Texture::parse(&uniform([128, 64, 32, 255])).unwrap().replace(0, &grey).unwrap();
        assert!(close(reflectivity(&gamma), [0.502, 0.502, 0.502, 0.251]), "{:?}", reflectivity(&gamma));
        // One channel keeps red, and an alpha the compiler left at zero over an opaque picture stays zero.
        let mut t = Tex::new(27, 4, 4, 1);
        t.reflectivity = [0.0; 4];
        let out = Texture::parse(&t.file(&[0; 8])).unwrap().replace(0, &solid(4, 4, [128, 50, 50, 255])).unwrap();
        assert!(close(reflectivity(&out), [0.502, 0.0, 0.0, 0.0]), "{:?}", reflectivity(&out));
        let mut t = Tex::new(1, 4, 4, 1);
        t.reflectivity = [0.0; 4];
        let out = Texture::parse(&t.file(&[0; 8])).unwrap().replace(0, &solid(4, 4, [255, 255, 255, 255])).unwrap();
        assert!(close(reflectivity(&out), [1.0, 1.0, 1.0, 0.0]), "{:?}", reflectivity(&out));
    }

    // An RGBA8888 file with `mips` mips of `w` x `h`, every pixel `px`, and `red` as its edit info.
    fn flat(w: u16, h: u16, mips: u8, px: [u8; 4], red: &[u8]) -> Vec<u8> {
        let mut t = Tex::new(4, w, h, mips);
        // The mean of stored values, so the texture reads as not sRGB.
        t.reflectivity = [f32::from(px[0]) / 255.0 * 1.5; 4];
        let n: usize = (0..mips).map(|m| usize::from((w >> m).max(1)) * usize::from((h >> m).max(1))).sum();
        crate::testutil::file_with(&[(s2_resource::FourCC::REDI, red.to_vec())], &t.data(), &px.repeat(n))
    }

    #[test]
    fn mips_follow_the_compilers_filter() {
        // 3x2 to 1x1: the compiler's three-tap weights add up to 1.5 on the even axis, so a flat 100 becomes 150.
        let f = flat(3, 2, 2, [100, 100, 100, 255], b"Mip Box");
        let out = Texture::parse(&f).unwrap().replace(0, &solid(3, 2, [100, 100, 100, 255])).unwrap();
        assert_eq!(&Texture::parse(&out).unwrap().mip(1).unwrap()[..], &[150, 150, 150, 255]);
    }

    #[test]
    fn the_reflectivity_is_the_mean_of_the_smallest_generated_mip() {
        // The chain goes down to 1x1 even when the file keeps one mip; with no mip filter it is mip 0 alone.
        let image = solid(3, 2, [100, 100, 100, 255]);
        let want = crate::filter::Planes::from_rgba8(&[100, 100, 100, 255].repeat(6), 3, 2, false).quarter().mean();
        for mips in [1, 2] {
            let f = flat(3, 2, mips, [100, 100, 100, 255], b"Mip Box");
            assert_eq!(reflectivity(&Texture::parse(&f).unwrap().replace(0, &image).unwrap()), want, "{mips}");
        }
        let f = flat(3, 2, 1, [100, 100, 100, 255], b"Texture Compiler Version Mip None");
        let none = reflectivity(&Texture::parse(&f).unwrap().replace(0, &image).unwrap());
        let top = crate::filter::Planes::from_rgba8(&[100, 100, 100, 255].repeat(6), 3, 2, false);
        assert_eq!(none, top.mean());
        assert_ne!(none, want);
    }

    #[test]
    fn the_thumbnail_wraps_its_edges_unless_the_texture_clamps() {
        // 16x16, the last column white: the thumbnail's first column reaches it only when wrapping.
        let px: Vec<u8> = (0..256).flat_map(|i| if i % 16 == 15 { [255; 4] } else { [0, 0, 0, 255] }).collect();
        let image = Image::rgba8(16, 16, px).unwrap();
        let first = |flags: u16| {
            let mut t = Tex::new(4, 16, 16, 1);
            (t.flags, t.extra) = (flags, vec![(1, opaque_thumb())]);
            let out = Texture::parse(&t.file(&[0; 1024])).unwrap().replace(0, &image).unwrap();
            thumb(&out)[0]
        };
        assert!(first(0) > 40, "{}", first(0));
        assert!(first((Flags::CLAMP_S.0) | Flags::CLAMP_T.0) < 8, "{}", first(3));
    }

    #[test]
    fn a_new_ati1n_texture_is_laid_out_as_the_compiler_lays_one_out() {
        // 64x16 grey ramp: a whole block chain down to 16x4, kind 1 only, mean colour in red alone.
        let px: Vec<u8> = (0..64 * 16u32).flat_map(|i| [(i % 64 * 4) as u8, 9, 9, 255]).collect();
        let f = ati1n_texture(&Image::rgba8(64, 16, px).unwrap()).unwrap();
        let t = Texture::parse(&f).unwrap();
        let h = t.header();
        assert_eq!((h.format, h.flags.0, h.width, h.height, h.depth, h.mip_count), (Format::ATI1N, 0, 64, 16, 1, 3));
        assert_eq!(h.extra.iter().map(|e| (e.kind.0, e.size)).collect::<Vec<_>>(), [(1, 1024)]);
        assert_eq!(h.reflectivity[1..], [0.0; 3]);
        assert!((h.reflectivity[0] - 0.494).abs() < 0.01, "{:?}", h.reflectivity);
        assert_eq!(t.layout().unwrap().slack, 0);
        assert!(t.resource().find(s2_resource::FourCC::RED2).is_some());
        assert!(crate::ycocg::names(t.resource(), "Mip Box"));
        let Pixels::Rgba8(back) = t.decode(0, 0).unwrap().pixels else { unreachable!() };
        assert!(back.as_chunks::<4>().0.iter().enumerate().all(|(i, p)| p[0].abs_diff((i % 64 * 4) as u8) <= 8));
        // A 1x1 picture is scaled up 4 times to a 4x4 block and records its own size in kind 3.
        let f = ati1n_texture(&solid(1, 1, [200, 0, 0, 255])).unwrap();
        let t = Texture::parse(&f).unwrap();
        let h = t.header();
        assert_eq!((h.width, h.height, h.mip_count), (4, 4, 1));
        assert_eq!(t.extra(ExtraKind::FILL_TO_POWER_OF_TWO).map(|p| (p.len(), p[..6].to_vec())), Some((128, vec![0, 0, 1, 0, 1, 0])));
        assert!(near(&thumb(&f), [200, 0, 0, 0], 4));
        // 3x1 is scaled up to 12x4; its mean is that of its own 1x1 mip, the clamped mean of two columns.
        let f = ati1n_texture(&Image::rgba8(3, 1, [0, 0, 0, 255, 0, 0, 0, 255, 255, 0, 0, 255].to_vec()).unwrap()).unwrap();
        let t = Texture::parse(&f).unwrap();
        assert_eq!((t.header().width, t.header().height, t.header().mip_count), (12, 4, 1));
        assert_eq!(t.extra(ExtraKind::FILL_TO_POWER_OF_TWO).map(|p| p[..6].to_vec()), Some(vec![0, 0, 3, 0, 1, 0]));
        assert_eq!(reflectivity(&f), [0.0; 4]);
        // A short side of 3 is not scaled.
        let t = ati1n_texture(&solid(3, 8, [9, 0, 0, 255])).unwrap();
        assert_eq!((Texture::parse(&t).unwrap().header().width, Texture::parse(&t).unwrap().header().height), (3, 8));
    }

    #[test]
    fn a_new_ati1n_texture_is_bound_by_the_limit_on_its_float_pictures() {
        // Three pictures of 16 bytes a pixel of the canvas: 64x64 takes 196,608; a 1x1 picture's 4x4 canvas 768.
        let image = solid(64, 64, [9, 0, 0, 255]);
        let got = ati1n_texture_with(&image, Limits::new(196_607)).map(|v| v.len());
        assert!(matches!(got, Err(Error::UnpackedTooLarge { size: 196_608, max: 196_607 })), "{got:?}");
        assert!(ati1n_texture_with(&image, Limits::new(196_608)).is_ok());
        assert!(matches!(ati1n_texture_with(&solid(1, 1, [9, 0, 0, 255]), Limits::new(767)), Err(Error::UnpackedTooLarge { size: 768, .. })));
    }

    // 2048x2048 BC7 of zeros from a few bytes: raw 4 MiB, but 16 bytes a pixel as floats.
    fn big_bc7() -> Vec<u8> {
        let raw = zstd(&vec![0u8; 2048 * 2048]);
        let mut t = Tex::new(20, 2048, 2048, 1);
        t.extra = vec![(4, mip_table(2, &[raw.len() as u32]))];
        t.file(&raw)
    }

    #[test]
    fn the_default_limit_lets_a_4096_square_picture_through_every_filter() {
        for f in [MipFilters::BOX, MipFilters::TRANSLUCENT, MipFilters::ALPHA_TEST] {
            assert!(float_bytes(4096, 4096, f) <= Limits::default().max_bytes as u64);
        }
        assert_eq!(float_bytes(4096, 4096, MipFilters::BOX) * 4, float_bytes(4096, 4096, MipFilters::ALPHA_TEST) * 3);
    }

    #[test]
    fn float_pictures_are_bound_by_the_limit_before_they_are_allocated() {
        let f = big_bc7();
        let tex = Texture::parse(&f).unwrap();
        let small = Limits::new(64 << 20);
        // The raw mips and the 8-bit decode fit; three float pictures of 64 MiB do not.
        let got = tex.replace_with(0, &solid(2048, 2048, [1, 2, 3, 255]), small).map(|v| v.len());
        assert!(matches!(got, Err(Error::UnpackedTooLarge { size, max }) if size == 3 * 16 * 2048 * 2048 && max == 64 << 20), "{got:?}");
        // A tiny image over the huge original: the colour space guess alone is refused.
        let got = tex.resize_with(&solid(4, 4, [1, 2, 3, 255]), small).map(|v| v.len());
        assert!(matches!(got, Err(Error::UnpackedTooLarge { .. })), "{got:?}");
        // The new image's own pictures count too.
        let tiny = Tex::new(20, 4, 4, 1).file(&[0; 16]);
        let got = Texture::parse(&tiny).unwrap().resize_with(&solid(2048, 2048, [1, 2, 3, 255]), small).map(|v| v.len());
        assert!(matches!(got, Err(Error::UnpackedTooLarge { .. })), "{got:?}");
        // Room for them lets the build through.
        assert!(tex.replace_with(0, &solid(2048, 2048, [1, 2, 3, 255]), Limits::new(256 << 20)).is_ok());
    }

    // 4x4: in every 2x2 cell an opaque red texel at the top left and three clear blue ones.
    fn cells() -> Vec<u8> {
        (0..16).flat_map(|i| if i % 2 == 0 && i / 4 % 2 == 0 { [255, 0, 0, 255] } else { [0, 0, 255, 0] }).collect()
    }

    fn rgba_named(mips: &[&str]) -> Vec<u8> {
        crate::testutil::named_file(&Tex::new(4, 4, 4, 3), mips, &[0; 84])
    }

    #[test]
    fn replace_builds_the_mips_the_edit_info_names() {
        let image = Image::rgba8(4, 4, cells()).unwrap();
        let out = Texture::parse(&rgba_named(&["AlphaWeighted", "Box"])).unwrap().replace(0, &image).unwrap();
        let t = Texture::parse(&out).unwrap();
        // Colour weighted by alpha: red with a quarter of the alpha; clear texels take their neighbours' red.
        assert_eq!(&t.mip(1).unwrap()[..], &[255, 0, 0, 64].repeat(4)[..]);
        assert_eq!(&t.mip(0).unwrap()[..], &cells().as_chunks::<4>().0.iter().flat_map(|p| [255, 0, 0, p[3]]).collect::<Vec<_>>()[..]);
        // The mean colour is the alpha-weighted 1x1.
        assert_eq!(reflectivity(&out), [1.0, 0.0, 0.0, 0.25]);
        let boxed = Texture::parse(&rgba_named(&["Box"])).unwrap().replace(0, &image).unwrap();
        assert_eq!(&Texture::parse(&boxed).unwrap().mip(1).unwrap()[..], &[64, 0, 191, 64].repeat(4)[..]);
    }

    #[test]
    fn alpha_weighted_mip_0_fills_clear_texels_up_to_two_away() {
        // 8x8, the first column opaque red, the rest clear blue.
        let px: Vec<u8> = (0..64).flat_map(|i| if i % 8 == 0 { [255, 0, 0, 255] } else { [0, 0, 255, 0] }).collect();
        let f = crate::testutil::named_file(&Tex::new(4, 8, 8, 1), &["AlphaWeighted", "Box"], &[0; 256]);
        let out = Texture::parse(&f).unwrap().replace(0, &Image::rgba8(8, 8, px).unwrap()).unwrap();
        let top = Texture::parse(&out).unwrap().mip(0).unwrap().into_owned();
        let row: Vec<&[u8]> = top.chunks(4).take(4).collect();
        assert_eq!(row, [&[255, 0, 0, 255][..], &[255, 0, 0, 0], &[255, 0, 0, 0], &[0, 0, 255, 0]]);
    }

    // 8x8 RGBA8888 with a whole chain: a bright corner of alpha that box mips shrink.
    fn corner() -> (Vec<u8>, crate::filter::Planes) {
        let px: Vec<u8> = (0..64)
            .flat_map(|i| {
                let (x, y) = (i % 8, i / 8);
                [
                    200,
                    100,
                    50,
                    if x < 3 && y < 3 {
                        255
                    } else if x < 5 && y < 5 {
                        77
                    } else {
                        0
                    },
                ]
            })
            .collect();
        let planes = crate::filter::Planes::from_rgba8(&px, 8, 8, false);
        (px, planes)
    }

    #[test]
    fn replace_filtered_builds_and_names_other_filters() {
        let (px, planes) = corner();
        let f = crate::testutil::named_file(&Tex::new(4, 8, 8, 4), &["Box"], &[0; 340]);
        let out = Texture::parse(&f).unwrap().replace_filtered(0, &Image::rgba8(8, 8, px.clone()).unwrap(), MipFilters::ALPHA_TEST).unwrap();
        let t = Texture::parse(&out).unwrap();
        assert_eq!(t.mip_filters(), MipFilters::ALPHA_TEST);
        let kept = planes.quarter_preserving(planes.coverage(1.0));
        let alpha: Vec<u8> = t.mip(1).unwrap().as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        assert_eq!(alpha, kept.to_rgba8().as_chunks::<4>().0.iter().map(|p| p[3]).collect::<Vec<_>>());
        assert_ne!(alpha, planes.quarter().to_rgba8().as_chunks::<4>().0.iter().map(|p| p[3]).collect::<Vec<_>>());
        // The same filters as the file's leave its edit info alone; resize names them too.
        let same = Texture::parse(&f).unwrap().replace_filtered(0, &Image::rgba8(8, 8, px.clone()).unwrap(), MipFilters::BOX).unwrap();
        assert_eq!(
            Texture::parse(&same).unwrap().resource().find(s2_resource::FourCC::RED2),
            Texture::parse(&f).unwrap().resource().find(s2_resource::FourCC::RED2)
        );
        let resized = Texture::parse(&f).unwrap().resize_filtered(&Image::rgba8(8, 8, px).unwrap(), MipFilters::TRANSLUCENT).unwrap();
        assert_eq!(Texture::parse(&resized).unwrap().mip_filters(), MipFilters::TRANSLUCENT);
    }

    #[test]
    fn alpha_weighted_and_coverage_mips_need_power_of_two_sides() {
        let f = crate::testutil::named_file(&Tex::new(4, 6, 4, 1), &["AlphaWeighted", "Box"], &[0; 96]);
        let t = Texture::parse(&f).unwrap();
        let image = solid(6, 4, [9, 9, 9, 255]);
        assert!(matches!(t.replace(0, &image), Err(Error::MipFilterSize { width: 6, height: 4 })));
        assert!(matches!(t.replace_filtered(0, &image, MipFilters::ALPHA_TEST), Err(Error::MipFilterSize { .. })));
        assert!(t.replace_filtered(0, &image, MipFilters::BOX).is_ok());
    }

    #[test]
    fn resize_ends_the_chain_where_the_compiler_does() {
        let mips = |format: u8, w: u16, h: u16, n: u8, to: (u32, u32)| {
            let t = Tex::new(format, w, h, n);
            let size: u64 = (0..n).map(|m| Format(format).face_bytes((w >> m).max(1), (h >> m).max(1)).unwrap()).sum();
            let f = t.file(&vec![0; size as usize]);
            let out = Texture::parse(&f).unwrap().resize(&solid(to.0, to.1, [1, 2, 3, 255])).unwrap();
            Texture::parse(&out).unwrap().header().mip_count
        };
        // Block formats stop before a side drops under 4; plain ones go down to 1x1; a lone mip of a plain format stays one.
        assert_eq!(mips(28, 64, 64, 1, (128, 128)), 1);
        assert_eq!(mips(20, 16, 16, 3, (6, 6)), 1);
        assert_eq!(mips(20, 16, 16, 3, (64, 8)), 2);
        assert_eq!(mips(4, 8, 8, 4, (64, 16)), 7);
        // A chain the compiler cut short keeps its smallest size.
        assert_eq!(mips(20, 64, 64, 2, (128, 128)), 3);
        // A 4x4 block texture's one mip is its whole chain, so a larger size gets the whole chain too.
        assert_eq!((mips(27, 4, 4, 1, (1024, 1024)), mips(20, 8, 8, 1, (64, 64))), (9, 1));
    }

    #[test]
    fn wrong_images_and_targets_are_errors() {
        let f = Tex::new(4, 2, 2, 1).file(&[0; 16]);
        let tex = Texture::parse(&f).unwrap();
        assert!(matches!(tex.replace(0, &solid(4, 2, [0; 4])), Err(Error::ImageSize { got: (4, 2), want: (2, 2) })));
        assert!(matches!(tex.replace(1, &solid(2, 2, [0; 4])), Err(Error::Target { layer: 1, layers: 1, .. })));
        let hdr = Image { width: 2, height: 2, pixels: Pixels::Rgba16F(vec![0; 16]) };
        assert!(matches!(tex.replace(0, &hdr), Err(Error::PixelKind(Format::RGBA8888))));
        assert!(matches!(tex.resize(&solid(70000, 1, [0; 4])), Err(Error::Dimension { width: 70000, height: 1 })));
        let mut vol = Tex::new(4, 2, 2, 1);
        (vol.flags, vol.depth) = (Flags::VOLUME.0, 2);
        let f = vol.file(&[0; 32]);
        assert!(matches!(Texture::parse(&f).unwrap().replace(0, &solid(2, 2, [0; 4])), Err(Error::Volume)));
        assert!(matches!(Texture::parse(&f).unwrap().resize(&solid(2, 2, [0; 4])), Err(Error::NotFlat)));
        let mut arr = Tex::new(4, 2, 2, 1);
        (arr.flags, arr.depth) = (Flags::ARRAY.0, 2);
        let f = arr.file(&[0; 32]);
        assert!(matches!(Texture::parse(&f).unwrap().resize(&solid(2, 2, [0; 4])), Err(Error::NotFlat)));
        let f = Tex::new(19, 4, 4, 1).file(&[0; 16]);
        assert!(matches!(Texture::parse(&f).unwrap().replace(0, &solid(4, 4, [0; 4])), Err(Error::Unsupported(Format::BC6H))));
    }
}
