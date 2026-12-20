use std::io::Cursor;

use intel_tex_2::{bc1, bc3, bc4, bc5, bc7, RSurface, RgSurface, RgbaSurface};

use crate::header::u32_at;
use crate::image::rgba_len;
use crate::texture::raw_sizes;
use crate::{Error, ExtraKind, Flags, Format, Image, Limits, Pixels, Result, Texture};

impl Texture<'_> {
    /// Every mip of one layer rebuilt from `image`, which has the stored size of mip 0: each mip is the one above it
    /// box-filtered, encoded in the texture's own format. Other layers, the DATA block and the other blocks are kept;
    /// compressed mips are written raw and the mip table lists their raw sizes. A YCoCg DXT5 texture is written as scaled
    /// YCoCg and takes only an opaque image ([`Error::YcocgAlpha`]).
    pub fn replace(&self, layer: u32, image: &Image) -> Result<Vec<u8>> {
        self.replace_with(layer, image, Limits::default())
    }

    /// [`Texture::replace`] with `limits`: `max_bytes` bounds the raw size of all mips together.
    pub fn replace_with(&self, layer: u32, image: &Image, limits: Limits) -> Result<Vec<u8>> {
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
        let ycocg = self.ycocg_target(image)?;
        let top = rgba8(image, format)?;
        let mut current = top.to_vec();
        let (mut w, mut hh) = (usize::from(h.width), usize::from(h.height));
        let mut mips = Vec::with_capacity(layout.levels.len());
        let mut level32 = None;
        for level in &layout.levels {
            let (lw, lh) = (usize::from(level.width), usize::from(level.height));
            if (lw, lh) != (w, hh) {
                current = downsample(&current, w, hh, lw, lh);
                (w, hh) = (lw, lh);
            }
            let mut bytes = self.level_bytes(level, limits)?.into_owned();
            let at = layer as usize * level.face_bytes;
            let encoded = encode(format, ycocg, &current, w, hh);
            if (w, hh) == (32, 32) {
                level32 = Some((current.clone(), encoded.clone()));
            }
            bytes[at..at + level.face_bytes].copy_from_slice(&encoded);
            mips.push(bytes);
        }
        let mut data = self.data().to_vec();
        // The thumbnail shows the first layer.
        if layer == 0 {
            self.set_thumbnail(&mut data, top, usize::from(h.width), usize::from(h.height), level32, ycocg);
        }
        let mut pixels = Vec::new();
        match layout.table {
            Some(t) => raw_sizes(&mut data, t.sizes_at, &layout.levels),
            None => pixels.extend_from_slice(&self.pixels()[..layout.slack]),
        }
        for m in mips.iter().rev() {
            pixels.extend_from_slice(m);
        }
        self.rebuild(data, pixels)
    }

    /// The 2D texture rebuilt at `image`'s size in its own format, down to a short side of 4 pixels for block formats or
    /// 1 for the others; the header's size and mip count and the fill-to-power-of-two entry are set to match.
    pub fn resize(&self, image: &Image) -> Result<Vec<u8>> {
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
        let ycocg = self.ycocg_target(image)?;
        let rgba = rgba8(image, format)?;
        let floor = if format.block_bytes().is_some() { 4 } else { 1 };
        let (mut mips, mut short) = (1u8, width.min(height));
        while short > floor {
            short /= 2;
            mips += 1;
        }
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
        let mut levels = Vec::with_capacity(usize::from(mips));
        let mut current = rgba.to_vec();
        let (mut w, mut hh) = (usize::from(width), usize::from(height));
        let mut level32 = None;
        for mip in 0..mips {
            let (lw, lh) = ((usize::from(width) >> mip).max(1), (usize::from(height) >> mip).max(1));
            if (lw, lh) != (w, hh) {
                current = downsample(&current, w, hh, lw, lh);
                (w, hh) = (lw, lh);
            }
            let encoded = encode(format, ycocg, &current, w, hh);
            if (w, hh) == (32, 32) {
                level32 = Some((current.clone(), encoded.clone()));
            }
            levels.push(encoded);
        }
        self.set_thumbnail(&mut data, rgba, usize::from(width), usize::from(height), level32, ycocg);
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
        self.rebuild(data, pixels)
    }

    /// Rebuilds the 32x32 DXT5 thumbnail (extra kind 1) in `data` from the new picture, in the form the game's files hold it:
    /// a DXT5 texture's own 32x32 mip when it has one, else the picture squeezed to 32x32 by area; one-channel and two-channel
    /// formats keep only red, or red and green; YCoCg stays YCoCg; an alpha the original left at zero stays zero.
    fn set_thumbnail(&self, data: &mut [u8], top: &[u8], w: usize, h: usize, level32: Option<(Vec<u8>, Vec<u8>)>, ycocg: bool) {
        let Some(e) = self.header().find(ExtraKind::FALLBACK_BITS) else { return };
        let Some(at) = (e.offset + e.size).checked_sub(1024).filter(|at| *at >= e.offset) else { return };
        let Some(slot) = data.get_mut(at..at + 1024) else { return };
        let format = self.header().format;
        if let Some((_, bytes)) = &level32 {
            if format == Format::DXT5 && !ycocg {
                slot.copy_from_slice(bytes);
                return;
            }
        }
        let clear = no_alpha(slot);
        let mut px = match level32 {
            Some((rgba, _)) => rgba,
            None => area32(top, w, h),
        };
        for p in px.as_chunks_mut::<4>().0 {
            match format {
                Format::ATI1N => p[1..].fill(0),
                Format::ATI2N => p[2..].fill(0),
                _ if clear => p[3] = 0,
                _ => {}
            }
        }
        let thumb = if ycocg { encode_ycocg(&px, 32, 32) } else { strips(&px, 32, 32, 16, bc3::compress_blocks_into) };
        slot.copy_from_slice(&thumb);
    }

    /// Whether the mips are scaled YCoCg; such a texture has no alpha, so the image must be opaque.
    fn ycocg_target(&self, image: &Image) -> Result<bool> {
        if self.header().format != Format::DXT5 || !self.is_ycocg() {
            return Ok(false);
        }
        match &image.pixels {
            Pixels::Rgba8(px) if px.as_chunks::<4>().0.iter().any(|p| p[3] != 255) => Err(Error::YcocgAlpha),
            _ => Ok(true),
        }
    }

    /// `image` as a new inline PNG that keeps this texture's flags and format; the size field ends at the DATA block,
    /// as in the game's files.
    pub fn png_replacement(&self, image: &Image) -> Result<Vec<u8>> {
        let h = self.header();
        if !h.format.is_inline() {
            return Err(Error::Unsupported(h.format));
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
    let (mut px, pw, ph) = pad(rgba, w, h);
    let mut codes = Vec::with_capacity(pw / 4 * ph / 4);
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
            codes.push(u16::from(done[2] >> 3));
        }
    }
    let mut out = strips(&px, pw, ph, 16, bc3::compress_blocks_into);
    // Both endpoints keep the block's exact scale code in their 5 blue bits.
    for (b, code) in out.as_chunks_mut::<16>().0.iter_mut().zip(codes) {
        for at in [8, 10] {
            let c = (u16::from_le_bytes([b[at], b[at + 1]]) & !31) | code;
            b[at..at + 2].copy_from_slice(&c.to_le_bytes());
        }
    }
    out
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

/// Whether every pixel of a DXT5 thumbnail has alpha 0.
fn no_alpha(dxt5: &[u8]) -> bool {
    let mut px = [0u8; 64];
    dxt5.as_chunks::<16>().0.iter().all(|b| {
        bcdec_rs::bc3(b, &mut px, 16);
        px.as_chunks::<4>().0.iter().all(|p| p[3] == 0)
    })
}

/// The image squeezed to 32x32, each pixel the mean of the source pixels under it (the nearest one when enlarging).
fn area32(rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; 32 * 32 * 4];
    for oy in 0..32 {
        let (y0, y1) = (oy * h / 32, ((oy + 1) * h / 32).max(oy * h / 32 + 1));
        for ox in 0..32 {
            let (x0, x1) = (ox * w / 32, ((ox + 1) * w / 32).max(ox * w / 32 + 1));
            let n = ((y1 - y0) * (x1 - x0)) as u64;
            for c in 0..4 {
                let sum: u64 = (y0..y1).flat_map(|y| (x0..x1).map(move |x| u64::from(rgba[(y * w + x) * 4 + c]))).sum();
                out[(oy * 32 + ox) * 4 + c] = ((sum + n / 2) / n) as u8;
            }
        }
    }
    out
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

/// Each pixel the rounded mean of a 2x2 square of the larger mip, the last row and column repeated at the edges.
fn downsample(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    let mut out = vec![0u8; dw * dh * 4];
    for y in 0..dh {
        let (y0, y1) = ((2 * y).min(sh - 1), (2 * y + 1).min(sh - 1));
        for x in 0..dw {
            let (x0, x1) = ((2 * x).min(sw - 1), (2 * x + 1).min(sw - 1));
            for c in 0..4 {
                let at = |px: usize, py: usize| u32::from(src[(py * sw + px) * 4 + c]);
                let sum = at(x0, y0) + at(x1, y0) + at(x0, y1) + at(x1, y1);
                out[(y * dw + x) * 4 + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    out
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
        let mut t = Tex::new(28, 16, 8, 2);
        t.extra = vec![(3, vec![0, 0, 16, 0, 8, 0])];
        let f = t.file(&vec![0; 512 + 128]);
        let out = Texture::parse(&f).unwrap().resize(&solid(6, 3, [1, 2, 3, 4])).unwrap();
        let back = Texture::parse(&out).unwrap();
        let h = back.header();
        assert_eq!((h.width, h.height, h.mip_count, back.fill_size()), (6, 3, 2, Some((6, 3))));
        assert_eq!(back.pixels().len(), 3 * 4 + 6 * 3 * 4);
        let bc = Tex::new(1, 16, 16, 1);
        let f = bc.file(&[0; 128]);
        let out = Texture::parse(&f).unwrap().resize(&solid(16, 16, [0; 4])).unwrap();
        assert_eq!(Texture::parse(&out).unwrap().header().mip_count, 3);
        let mut packed = Tex::new(4, 2, 2, 1);
        packed.extra = vec![(4, mip_table(1, &[16]))];
        let f = packed.file(&[0; 16]);
        assert!(matches!(Texture::parse(&f).unwrap().resize(&solid(4, 4, [0; 4])), Err(Error::MipTable(_))));
        // A depth without the array or volume flag is not a layer count.
        let mut deep = Tex::new(4, 2, 2, 1);
        deep.depth = 5;
        let f = deep.file(&[0; 16]);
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
    fn a_ycocg_texture_has_no_alpha_to_replace() {
        let f = marked(&Tex::new(2, 4, 4, 1), &[0; 16]);
        let tex = Texture::parse(&f).unwrap();
        assert!(matches!(tex.replace(0, &solid(4, 4, [9, 9, 9, 128])), Err(Error::YcocgAlpha)));
        assert!(matches!(tex.resize(&solid(8, 8, [9, 9, 9, 0])), Err(Error::YcocgAlpha)));
        assert!(tex.replace(0, &solid(4, 4, [9, 9, 9, 255])).is_ok());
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
        // A thumbnail the compiler left without alpha keeps none.
        let mut t = Tex::new(4, 8, 8, 1);
        t.extra = vec![(1, vec![0; 1024])];
        let out = Texture::parse(&t.file(&[0; 256])).unwrap().replace(0, &image).unwrap();
        assert!(near(&thumb(&out), [200, 100, 50, 0], 4));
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
