use crate::{Error, Format, Image, Limits, Pixels, Result, Texture};

/// One 4x4 block into a 16-pixel scratch area of the given row pitch.
type Block = fn(&[u8], &mut [u8], usize);

impl Texture<'_> {
    /// One layer of one mip as stored: the full canvas, not cropped to [`Texture::display_size`]. An inline image has
    /// only mip 0, layer 0, at the size its own header gives.
    pub fn decode(&self, mip: u8, layer: u32) -> Result<Image> {
        self.decode_with(mip, layer, Limits::default())
    }

    /// [`Texture::decode`] with `limits` on the decompressed mip and the decoded image.
    pub fn decode_with(&self, mip: u8, layer: u32, limits: Limits) -> Result<Image> {
        let format = self.header().format;
        if format.is_inline() {
            if (mip, layer) != (0, 0) {
                return Err(Error::Target { mip, layer, mips: 1, layers: 1 });
            }
            return inline(self.pixels(), limits);
        }
        if !decodable(format) {
            return Err(Error::Unsupported(format));
        }
        let layout = self.layout()?;
        let target = Error::Target { mip, layer, mips: self.header().mip_count, layers: 0 };
        let level = layout.levels.get(usize::from(mip)).ok_or(target)?;
        let (w, h) = (usize::from(level.width), usize::from(level.height));
        let per_pixel = if matches!(format, Format::BC6H | Format::RGBA16161616F) { 8 } else { 4 };
        let out = (w * h * per_pixel) as u64;
        if out > limits.max_bytes as u64 {
            return Err(Error::TooLarge { mip, size: out, max: limits.max_bytes });
        }
        let src = self.layer_with(mip, layer, limits)?;
        let mut rgba = match format {
            Format::RGBA8888 => src.to_vec(),
            Format::BGRA8888 => src.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect(),
            Format::R8_UNORM => src.iter().flat_map(|&r| [r, r, r, 255]).collect(),
            Format::A8 => src.iter().flat_map(|&a| [0, 0, 0, a]).collect(),
            Format::DXT1 => blocks(&src, w, h, 8, 4, bcdec_rs::bc1),
            Format::DXT5 => blocks(&src, w, h, 16, 4, bcdec_rs::bc3),
            Format::BC7 => blocks(&src, w, h, 16, 4, bcdec_rs::bc7),
            Format::ATI1N => blocks(&src, w, h, 8, 1, |b, d, p| bcdec_rs::bc4(b, d, p, false)).iter().flat_map(|&r| [r, r, r, 255]).collect(),
            Format::ATI2N => {
                blocks(&src, w, h, 16, 2, |b, d, p| bcdec_rs::bc5(b, d, p, false)).as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[1], 0, 255]).collect()
            }
            Format::BC6H => return Ok(hdr(w, h, bc6h(&src, w, h))),
            Format::RGBA16161616F => return Ok(hdr(w, h, src.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect())),
            other => return Err(Error::Unsupported(other)),
        };
        // Only stored DXT5 blocks hold scaled YCoCg; the game uploads them unchanged.
        if format == Format::DXT5 && self.is_ycocg() {
            ycocg_to_rgb(&mut rgba);
        }
        Ok(Image { width: w as u32, height: h as u32, pixels: Pixels::Rgba8(rgba) })
    }
}

fn decodable(f: Format) -> bool {
    matches!(
        f,
        Format::RGBA8888
            | Format::BGRA8888
            | Format::R8_UNORM
            | Format::A8
            | Format::DXT1
            | Format::DXT5
            | Format::BC7
            | Format::ATI1N
            | Format::ATI2N
            | Format::BC6H
            | Format::RGBA16161616F
    )
}

fn hdr(w: usize, h: usize, px: Vec<u16>) -> Image {
    Image { width: w as u32, height: h as u32, pixels: Pixels::Rgba16F(px) }
}

/// Block-compressed pixels, `channels` bytes per pixel, rows from the top left; edge blocks are cut to the image.
fn blocks(src: &[u8], w: usize, h: usize, block_bytes: usize, channels: usize, decode: Block) -> Vec<u8> {
    let pitch = w * channels;
    let mut out = vec![0u8; pitch * h];
    let mut scratch = vec![0u8; 16 * channels];
    for (i, block) in src.chunks_exact(block_bytes).enumerate().take(w.div_ceil(4) * h.div_ceil(4)) {
        let (bx, by) = (i % w.div_ceil(4) * 4, i / w.div_ceil(4) * 4);
        decode(block, &mut scratch, 4 * channels);
        let cols = (w - bx).min(4) * channels;
        for y in 0..(h - by).min(4) {
            let at = (by + y) * pitch + bx * channels;
            out[at..at + cols].copy_from_slice(&scratch[y * 4 * channels..y * 4 * channels + cols]);
        }
    }
    out
}

/// BC6H as half floats with alpha 1.0.
fn bc6h(src: &[u8], w: usize, h: usize) -> Vec<u16> {
    const ONE: u16 = 0x3C00;
    let mut out = vec![0u16; w * h * 4];
    let mut scratch = [0u16; 48];
    for (i, block) in src.as_chunks::<16>().0.iter().enumerate().take(w.div_ceil(4) * h.div_ceil(4)) {
        let (bx, by) = (i % w.div_ceil(4) * 4, i / w.div_ceil(4) * 4);
        bcdec_rs::bc6h_half(block, &mut scratch, 12, false);
        for y in 0..(h - by).min(4) {
            for x in 0..(w - bx).min(4) {
                let (s, d) = (y * 12 + x * 3, ((by + y) * w + bx + x) * 4);
                out[d..d + 4].copy_from_slice(&[scratch[s], scratch[s + 1], scratch[s + 2], ONE]);
            }
        }
    }
    out
}

/// An inline PNG or JPEG, chosen by its magic as the game does. Fully transparent pixels are made black.
fn inline(bytes: &[u8], limits: Limits) -> Result<Image> {
    let reader = || image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| Error::Inline(e.to_string()));
    let failed = |e: image::ImageError| Error::Inline(e.to_string());
    // The size from the image's own header bounds the RGBA buffer before anything is decoded.
    let (width, height) = reader()?.into_dimensions().map_err(failed)?;
    let size = u64::from(width) * u64::from(height) * 4;
    if size > limits.max_bytes as u64 {
        return Err(Error::TooLarge { mip: 0, size, max: limits.max_bytes });
    }
    let mut reader = reader()?;
    let mut caps = image::Limits::default();
    caps.max_alloc = Some(limits.max_bytes as u64);
    reader.limits(caps);
    let img = reader.decode().map_err(failed)?.to_rgba8();
    let (width, height) = img.dimensions();
    let mut rgba = img.into_raw();
    for p in rgba.as_chunks_mut::<4>().0 {
        if p[3] == 0 {
            p[..3].fill(0);
        }
    }
    Ok(Image { width, height, pixels: Pixels::Rgba8(rgba) })
}

/// The inverse of the compiler's scaled YCoCg in DXT5: R = Co, G = Cg, B = scale, A = Y.
pub(crate) fn ycocg_to_rgb(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let scale = (i32::from(p[2]) >> 3) + 1;
        let co = (i32::from(p[0]) - 128) / scale;
        let cg = (i32::from(p[1]) - 128) / scale;
        let y = i32::from(p[3]);
        p[0] = (y + co - cg).clamp(0, 255) as u8;
        p[1] = (y + cg).clamp(0, 255) as u8;
        p[2] = (y - co - cg).clamp(0, 255) as u8;
        p[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use s2_resource::FourCC;

    use super::*;
    use crate::testutil::{file_with, Tex};

    fn decode(t: &Tex, px: &[u8]) -> Result<Image> {
        Texture::parse(&t.file(px)).unwrap().decode(0, 0)
    }

    fn rgba(img: &Image) -> &[u8] {
        match &img.pixels {
            Pixels::Rgba8(p) => p,
            Pixels::Rgba16F(_) => panic!("expected 8-bit pixels"),
        }
    }

    fn png(w: u32, h: u32, px: &[u8]) -> Vec<u8> {
        let img = image::RgbaImage::from_raw(w, h, px.to_vec()).unwrap();
        let mut bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        bytes
    }

    fn marked(t: &Tex, px: &[u8]) -> Vec<u8> {
        file_with(&[(FourCC::REDI, b"Texture Compiler Version Image YCoCg Conversion".to_vec())], &t.data(), px)
    }

    #[test]
    fn uncompressed_pixels_are_copied_or_swapped() {
        let px = [1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(rgba(&decode(&Tex::new(4, 2, 1, 1), &px).unwrap()), px);
        assert_eq!(rgba(&decode(&Tex::new(28, 2, 1, 1), &px).unwrap()), [3, 2, 1, 4, 7, 6, 5, 8]);
    }

    #[test]
    fn one_channel_formats_are_spread_or_become_alpha() {
        let px = [7, 200];
        assert_eq!(rgba(&decode(&Tex::new(33, 2, 1, 1), &px).unwrap()), [7, 7, 7, 255, 200, 200, 200, 255]);
        assert_eq!(rgba(&decode(&Tex::new(32, 2, 1, 1), &px).unwrap()), [0, 0, 0, 7, 0, 0, 0, 200]);
    }

    #[test]
    fn blocks_are_cut_to_the_mip_size() {
        // DXT1, 6x2: two blocks, colour 0 pure red, every index 0.
        let red = [0x00, 0xF8, 0, 0, 0, 0, 0, 0];
        let img = decode(&Tex::new(1, 6, 2, 1), &[red, red].concat()).unwrap();
        assert_eq!((img.width, img.height), (6, 2));
        assert!(rgba(&img).as_chunks::<4>().0.iter().all(|p| *p == [255, 0, 0, 255]));
        // ATI1N: one channel, repeated; ATI2N: red and green.
        let r = [200, 100, 0, 0, 0, 0, 0, 0];
        let g = [50, 10, 0, 0, 0, 0, 0, 0];
        assert!(rgba(&decode(&Tex::new(27, 4, 4, 1), &r).unwrap()).as_chunks::<4>().0.iter().all(|p| *p == [200, 200, 200, 255]));
        assert!(rgba(&decode(&Tex::new(21, 4, 4, 1), &[r, g].concat()).unwrap()).as_chunks::<4>().0.iter().all(|p| *p == [200, 50, 0, 255]));
    }

    #[test]
    fn half_float_formats_stay_half_floats() {
        let px: Vec<u8> = [0x3C00u16, 0x4000, 0, 0x3800].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(decode(&Tex::new(10, 1, 1, 1), &px).unwrap().pixels, Pixels::Rgba16F(vec![0x3C00, 0x4000, 0, 0x3800]));
        let img = decode(&Tex::new(19, 2, 2, 1), &[0; 16]).unwrap();
        let Pixels::Rgba16F(p) = img.pixels else { panic!("expected half floats") };
        assert_eq!((p.len(), p[3], p[15]), (16, 0x3C00, 0x3C00));
    }

    #[test]
    fn an_inline_png_is_decoded_by_its_magic_and_clear_pixels_turn_black() {
        let bytes = png(2, 1, &[10, 20, 30, 0, 1, 2, 3, 255]);
        let t = Tex::new(16, 2, 1, 1);
        let f = t.file(&bytes);
        let tex = Texture::parse(&f).unwrap();
        assert_eq!(rgba(&tex.decode(0, 0).unwrap()), [0, 0, 0, 0, 1, 2, 3, 255]);
        assert!(matches!(tex.decode(1, 0), Err(Error::Target { mip: 1, .. })));
        assert!(matches!(tex.decode_with(0, 0, Limits::new(4)), Err(Error::TooLarge { mip: 0, size: 8, max: 4 })));
        // The format number and the header's size and mip count do not choose or shape the image.
        let img = Texture::parse(&Tex::new(15, 9, 9, 3).file(&bytes)).unwrap().decode(0, 0).unwrap();
        assert_eq!((img.width, img.height, rgba(&img)), (2, 1, &[0, 0, 0, 0, 1, 2, 3, 255][..]));
        assert!(matches!(Texture::parse(&t.file(b"junk")).unwrap().decode(0, 0), Err(Error::Inline(_))));
    }

    #[test]
    fn only_dxt5_blocks_marked_ycocg_are_turned_back_into_rgb() {
        // DXT5 4x4: alpha 100 is Y; colour 0x8400 decodes to R 132 (Co), G 130 (Cg), B 0 (scale 1).
        let block = [100, 100, 0, 0, 0, 0, 0, 0, 0x00, 0x84, 0, 0, 0, 0, 0, 0];
        let f = marked(&Tex::new(2, 4, 4, 1), &block);
        assert_eq!(rgba(&Texture::parse(&f).unwrap().decode(0, 0).unwrap()), &[102, 102, 94, 255].repeat(16)[..]);
        // Plain pixels and an inline PNG (stored as plain RGB) keep what they hold.
        let f = marked(&Tex::new(4, 1, 1, 1), &[136, 128, 0, 100]);
        assert_eq!(rgba(&Texture::parse(&f).unwrap().decode(0, 0).unwrap()), [136, 128, 0, 100]);
        let f = marked(&Tex::new(18, 2, 1, 1), &png(2, 1, &[10, 20, 30, 255, 1, 2, 3, 255]));
        let tex = Texture::parse(&f).unwrap();
        assert!(tex.is_ycocg());
        assert_eq!(rgba(&tex.decode(0, 0).unwrap()), [10, 20, 30, 255, 1, 2, 3, 255]);
    }

    #[test]
    fn other_formats_and_large_images_are_refused() {
        assert!(matches!(decode(&Tex::new(5, 1, 1, 1), &[0, 0]), Err(Error::Unsupported(Format::R16))));
        assert!(matches!(decode(&Tex::new(31, 1, 1, 1), &[0; 4]), Err(Error::Unsupported(Format::R32_UINT))));
        assert!(matches!(decode(&Tex::new(34, 1, 1, 1), &[0; 4]), Err(Error::Unsupported(Format(34)))));
        let tex = Tex::new(4, 64, 64, 1);
        let f = tex.file(&[0; 64 * 64 * 4]);
        let small = Limits::new(1000);
        assert!(matches!(Texture::parse(&f).unwrap().decode_with(0, 0, small), Err(Error::TooLarge { size: 16384, max: 1000, .. })));
    }
}
