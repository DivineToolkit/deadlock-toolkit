use crate::{Error, Result};

/// Pixels in rows from the top left, four channels each.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Pixels {
    /// 8 bits a channel.
    Rgba8(Vec<u8>),
    /// IEEE half floats as their bits.
    Rgba16F(Vec<u16>),
}

/// A picture; `pixels` holds `width * height * 4` values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Row-major from the top left.
    pub pixels: Pixels,
}

impl Image {
    /// An 8-bit image; `pixels` must hold `width * height * 4` bytes.
    pub fn rgba8(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self> {
        let want = rgba_len(width, height);
        if pixels.len() != want {
            return Err(Error::ImageLen { got: pixels.len(), want });
        }
        Ok(Image { width, height, pixels: Pixels::Rgba8(pixels) })
    }

    /// The top-left `width` x `height`, each clamped to 1 and to the image's own size; an empty image comes back as it is.
    pub fn crop(&self, width: u32, height: u32) -> Result<Image> {
        let (got, want) = match &self.pixels {
            Pixels::Rgba8(px) => (px.len(), rgba_len(self.width, self.height)),
            Pixels::Rgba16F(px) => (px.len(), rgba_len(self.width, self.height)),
        };
        if got != want {
            return Err(Error::ImageLen { got, want });
        }
        if self.width == 0 || self.height == 0 {
            return Ok(self.clone());
        }
        let (w, h) = (width.clamp(1, self.width), height.clamp(1, self.height));
        if (w, h) == (self.width, self.height) {
            return Ok(self.clone());
        }
        fn rows<T: Copy>(px: &[T], stride: usize, w: usize, h: usize) -> Vec<T> {
            px.chunks(stride).take(h).flat_map(|row| &row[..w]).copied().collect()
        }
        let (stride, cw, ch) = (self.width as usize * 4, w as usize * 4, h as usize);
        let pixels = match &self.pixels {
            Pixels::Rgba8(px) => Pixels::Rgba8(rows(px, stride, cw, ch)),
            Pixels::Rgba16F(px) => Pixels::Rgba16F(rows(px, stride, cw, ch)),
        };
        Ok(Image { width: w, height: h, pixels })
    }
}

/// `width * height * 4`, or `usize::MAX` when that does not fit.
pub(crate) fn rgba_len(width: u32, height: u32) -> usize {
    (width as usize).checked_mul(height as usize).and_then(|n| n.checked_mul(4)).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_keeps_the_top_left() {
        let img = Image::rgba8(3, 2, (0..24).collect()).unwrap();
        assert_eq!(img.crop(2, 1).unwrap(), Image::rgba8(2, 1, (0..8).collect()).unwrap());
        assert_eq!(img.crop(0, 9).unwrap(), Image::rgba8(1, 2, vec![0, 1, 2, 3, 12, 13, 14, 15]).unwrap());
        assert!(matches!(Image::rgba8(2, 2, vec![0; 15]), Err(Error::ImageLen { got: 15, want: 16 })));
    }

    #[test]
    fn crop_never_panics_and_checks_the_pixel_length() {
        let empty = Image::rgba8(0, 0, vec![]).unwrap();
        assert_eq!(empty.crop(2, 2).unwrap(), empty);
        let wide = Image::rgba8(0, 3, vec![]).unwrap();
        assert_eq!(wide.crop(1, 1).unwrap(), wide);
        let short = Image { width: 4, height: 4, pixels: Pixels::Rgba8(vec![0; 8]) };
        assert!(matches!(short.crop(2, 2), Err(Error::ImageLen { got: 8, want: 64 })));
        let half = Image { width: 2, height: 1, pixels: Pixels::Rgba16F(vec![0; 3]) };
        assert!(matches!(half.crop(1, 1), Err(Error::ImageLen { got: 3, want: 8 })));
    }

    #[test]
    fn a_size_that_overflows_is_an_error() {
        assert!(matches!(Image::rgba8(u32::MAX, u32::MAX, vec![]), Err(Error::ImageLen { got: 0, .. })));
        assert!(matches!(Image::rgba8(1 << 31, 1 << 31, vec![]), Err(Error::ImageLen { got: 0, .. })));
    }
}
