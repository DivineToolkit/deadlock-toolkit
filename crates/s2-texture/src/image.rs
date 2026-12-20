use crate::{Error, Result};

/// Pixels in rows from the top left, four channels each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pixels {
    Rgba8(Vec<u8>),
    /// IEEE half floats as their bits.
    Rgba16F(Vec<u16>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
}

impl Image {
    /// An 8-bit image; `pixels` must hold `width * height * 4` bytes.
    pub fn rgba8(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self> {
        let want = width as usize * height as usize * 4;
        if pixels.len() != want {
            return Err(Error::ImageLen { got: pixels.len(), want });
        }
        Ok(Image { width, height, pixels: Pixels::Rgba8(pixels) })
    }

    /// The top-left `width` x `height`, each clamped to 1 and to the image's own size.
    pub fn crop(&self, width: u32, height: u32) -> Image {
        let (w, h) = (width.clamp(1, self.width.max(1)), height.clamp(1, self.height.max(1)));
        if (w, h) == (self.width, self.height) {
            return self.clone();
        }
        fn rows<T: Copy>(px: &[T], stride: usize, w: usize, h: usize) -> Vec<T> {
            px.chunks(stride).take(h).flat_map(|row| row.get(..w).unwrap_or(row)).copied().collect()
        }
        let (stride, cw, ch) = (self.width as usize * 4, w as usize * 4, h as usize);
        let pixels = match &self.pixels {
            Pixels::Rgba8(px) => Pixels::Rgba8(rows(px, stride, cw, ch)),
            Pixels::Rgba16F(px) => Pixels::Rgba16F(rows(px, stride, cw, ch)),
        };
        Image { width: w, height: h, pixels }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_keeps_the_top_left() {
        let img = Image::rgba8(3, 2, (0..24).collect()).unwrap();
        assert_eq!(img.crop(2, 1), Image::rgba8(2, 1, (0..8).collect()).unwrap());
        assert_eq!(img.crop(0, 9), Image::rgba8(1, 2, vec![0, 1, 2, 3, 12, 13, 14, 15]).unwrap());
        assert!(matches!(Image::rgba8(2, 2, vec![0; 15]), Err(Error::ImageLen { got: 15, want: 16 })));
    }
}
