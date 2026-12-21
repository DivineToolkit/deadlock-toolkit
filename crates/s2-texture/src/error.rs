use crate::Format;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Resource(#[from] s2_resource::ResourceError),
    #[error("the DATA block is {len} bytes, the texture header needs 40")]
    ShortHeader { len: usize },
    #[error("texture header version {0}, only 1 is read")]
    Version(u16),
    #[error("the DATA block is not the last block, so the pixels cannot be found")]
    DataNotLast,
    #[error("extra data table at {offset} with {count} entries does not fit in {len} bytes")]
    ExtraTable { offset: u64, count: u32, len: usize },
    #[error("extra data table at {offset} starts inside the 40-byte header")]
    ExtraOverlap { offset: u64 },
    #[error("extra data {index} (kind {kind}) at {offset} with {size} bytes does not fit in {len} bytes")]
    ExtraRange { index: usize, kind: u32, offset: u64, size: u32, len: usize },
    #[error("the texture's {what} is 0")]
    Zero { what: &'static str },
    #[error("the fill-to-power-of-two entry is {size} bytes, it needs 6")]
    FillEntry { size: usize },
    #[error("{0} mips, at most 16")]
    MipCount(u8),
    #[error("{0} has no known mip layout")]
    Format(Format),
    #[error("the mips need {need} bytes, {have} follow the DATA block")]
    Layout { need: u64, have: usize },
    #[error("compressed mip table: {0}")]
    MipTable(&'static str),
    #[error("mip {mip} is {size} bytes, more than the {max} allowed")]
    TooLarge { mip: u8, size: u64, max: usize },
    #[error("the unpacked texture is {size} bytes, more than the {max} allowed")]
    UnpackedTooLarge { size: u64, max: usize },
    #[error("mip {mip} does not decompress")]
    Decompress { mip: u8 },
    #[error("{}", target_text(*mip, *layer, *mips, *layers))]
    Target { mip: u8, layer: u32, mips: u8, layers: u32 },
    #[error("{0} is not supported here")]
    Unsupported(Format),
    #[error("inline image: {0}")]
    Inline(String),
    #[error("sprite sheet: {0}")]
    Sheet(&'static str),
    #[error("the image is {got:?}, the texture needs {want:?}")]
    ImageSize { got: (u32, u32), want: (u32, u32) },
    #[error("the image has {got} values, {want} expected for its size")]
    ImageLen { got: usize, want: usize },
    #[error("the image has the wrong kind of pixels for {0}")]
    PixelKind(Format),
    #[error("volume textures cannot be replaced layer by layer")]
    Volume,
    #[error("an image of {width}x{height} does not fit a texture, at most 65535 a side")]
    Dimension { width: u32, height: u32 },
    #[error("cube maps and textures with depth cannot be resized")]
    NotFlat,
    #[error("a YCoCg DXT5 texture has no alpha channel (its alpha holds the brightness), so the image must be opaque")]
    YcocgAlpha,
    #[error("DXT1 is written opaque only, so the image must be opaque")]
    Dxt1Alpha,
    #[error("alpha-weighted and coverage-preserving mips need power-of-two sides, the texture is {width}x{height}")]
    MipFilterSize { width: u16, height: u16 },
}

// `layers` is 0 when the mip itself is missing.
fn target_text(mip: u8, layer: u32, mips: u8, layers: u32) -> String {
    if layers == 0 {
        format!("no mip {mip}: the texture has {mips} mips")
    } else {
        format!("no mip {mip} layer {layer}: the texture has {layers} layers at that mip")
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_name_what_is_wrong() {
        assert_eq!(Error::Layout { need: 1024, have: 100 }.to_string(), "the mips need 1024 bytes, 100 follow the DATA block");
        assert_eq!(Error::Unsupported(Format::R16).to_string(), "R16 is not supported here");
        assert_eq!(Error::Target { mip: 2, layer: 0, mips: 2, layers: 0 }.to_string(), "no mip 2: the texture has 2 mips");
        assert_eq!(Error::Target { mip: 1, layer: 9, mips: 2, layers: 6 }.to_string(), "no mip 1 layer 9: the texture has 6 layers at that mip");
    }
}
