use std::fmt;

/// The pixel format byte of the texture header.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Format(pub u8);

impl Format {
    pub const DXT1: Self = Self(1);
    pub const DXT5: Self = Self(2);
    pub const RGBA8888: Self = Self(4);
    pub const R16: Self = Self(5);
    pub const RG1616: Self = Self(6);
    pub const R16F: Self = Self(8);
    pub const RGBA16161616F: Self = Self(10);
    pub const R32F: Self = Self(11);
    pub const JPEG_RGBA8888: Self = Self(15);
    pub const PNG_RGBA8888: Self = Self(16);
    pub const JPEG_DXT5: Self = Self(17);
    pub const PNG_DXT5: Self = Self(18);
    pub const BC6H: Self = Self(19);
    pub const BC7: Self = Self(20);
    pub const ATI2N: Self = Self(21);
    pub const ATI1N: Self = Self(27);
    pub const BGRA8888: Self = Self(28);
    pub const R32_UINT: Self = Self(31);
    pub const A8: Self = Self(32);
    pub const R8_UNORM: Self = Self(33);

    pub fn name(self) -> Option<&'static str> {
        Some(match self.0 {
            1 => "DXT1",
            2 => "DXT5",
            4 => "RGBA8888",
            5 => "R16",
            6 => "RG1616",
            8 => "R16F",
            10 => "RGBA16161616F",
            11 => "R32F",
            15 => "JPEG_RGBA8888",
            16 => "PNG_RGBA8888",
            17 => "JPEG_DXT5",
            18 => "PNG_DXT5",
            19 => "BC6H",
            20 => "BC7",
            21 => "ATI2N",
            27 => "ATI1N",
            28 => "BGRA8888",
            31 => "R32_UINT",
            32 => "A8",
            33 => "R8_UNORM",
            _ => return None,
        })
    }

    /// A PNG or JPEG file follows the DATA block instead of mips.
    pub fn is_inline(self) -> bool {
        matches!(self.0, 15..=18)
    }

    /// Bytes per 4x4 block, for block-compressed formats.
    pub fn block_bytes(self) -> Option<usize> {
        match self.0 {
            1 | 27 => Some(8),
            2 | 19..=21 => Some(16),
            _ => None,
        }
    }

    /// Bytes per pixel, for uncompressed formats.
    pub fn pixel_bytes(self) -> Option<usize> {
        match self.0 {
            32 | 33 => Some(1),
            5 | 8 => Some(2),
            4 | 6 | 11 | 28 | 31 => Some(4),
            10 => Some(8),
            _ => None,
        }
    }

    /// Bytes of one face of one mip of this size, `None` when the layout is unknown.
    pub fn face_bytes(self, width: u16, height: u16) -> Option<u64> {
        let (w, h) = (u64::from(width), u64::from(height));
        match (self.block_bytes(), self.pixel_bytes()) {
            (Some(b), _) => Some(w.div_ceil(4) * h.div_ceil(4) * b as u64),
            (None, Some(p)) => Some(w * h * p as u64),
            (None, None) => None,
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Some(n) => f.write_str(n),
            None => write!(f, "format {}", self.0),
        }
    }
}

impl fmt::Debug for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Format({self})")
    }
}

/// The flags word of the texture header. Bit 9 (0x200) is not read by the engine's texture loader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Flags(pub u16);

impl Flags {
    pub const CLAMP_S: Self = Self(1 << 0);
    pub const CLAMP_T: Self = Self(1 << 1);
    pub const CLAMP_U: Self = Self(1 << 2);
    pub const NO_LOD: Self = Self(1 << 3);
    pub const CUBE: Self = Self(1 << 4);
    pub const VOLUME: Self = Self(1 << 5);
    pub const ARRAY: Self = Self(1 << 6);
    /// After an inline decode, pixels with zero alpha take the colour of their neighbours.
    pub const ALPHA_BLEED: Self = Self(1 << 7);
    /// Inline images are recompressed to YCoCg DXT5 on load.
    pub const YCOCG_DXT5: Self = Self(1 << 8);
    pub const VIRTUAL_TEXTURE: Self = Self(1 << 10);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_layouts_of_the_formats_the_game_ships() {
        assert_eq!(
            (Format::BC7.to_string(), Format(34).to_string(), format!("{:?}", Format::ATI1N)),
            ("BC7".into(), "format 34".into(), "Format(ATI1N)".into())
        );
        assert!(Format::PNG_DXT5.is_inline() && Format::JPEG_RGBA8888.is_inline() && !Format::BGRA8888.is_inline());
        // Blocks round up: a 6x2 DXT1 mip is two 8-byte blocks.
        assert_eq!((Format::DXT1.face_bytes(6, 2), Format::BC7.face_bytes(1, 1), Format::ATI1N.face_bytes(8, 8)), (Some(16), Some(16), Some(32)));
        assert_eq!((Format::BGRA8888.face_bytes(3, 2), Format::RGBA16161616F.face_bytes(2, 2), Format(33).face_bytes(4, 4)), (Some(24), Some(32), Some(16)));
        assert_eq!((Format::PNG_RGBA8888.face_bytes(4, 4), Format(99).face_bytes(4, 4)), (None, None));
    }

    #[test]
    fn formats_31_to_33_are_named_and_sized() {
        let names: Vec<_> = (29..=34).map(|n| Format(n).name()).collect();
        assert_eq!(names, [None, None, Some("R32_UINT"), Some("A8"), Some("R8_UNORM"), None]);
        assert_eq!((Format::R32_UINT, Format::A8, Format::R8_UNORM), (Format(31), Format(32), Format(33)));
        let bytes: Vec<_> = (29..=34).map(|n| Format(n).face_bytes(3, 2)).collect();
        assert_eq!(bytes, [None, None, Some(24), Some(6), Some(6), None]);
        assert!(!Format(29).is_inline() && !Format(30).is_inline());
    }

    #[test]
    fn flags_are_bits() {
        assert_eq!((Flags::ALPHA_BLEED.0, Flags::YCOCG_DXT5.0, Flags::VIRTUAL_TEXTURE.0), (0x80, 0x100, 0x400));
        assert!(Flags(0x88).contains(Flags::ALPHA_BLEED) && Flags(0x108).contains(Flags::YCOCG_DXT5));
        let f = Flags(Flags::CUBE.0 | Flags::ARRAY.0);
        assert!(f.contains(Flags::CUBE) && f.contains(Flags::ARRAY) && !f.contains(Flags::VOLUME));
        assert!(Flags(0x88).contains(Flags::NO_LOD));
    }
}
