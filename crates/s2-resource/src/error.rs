use crate::FourCC;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ResourceError {
    #[error("{len} bytes, the header and block table need {need}")]
    TooShort { len: usize, need: u64 },
    #[error("header version {0}, the game reads only 12")]
    HeaderVersion(u16),
    #[error("declared size {declared} is larger than the file ({len} bytes)")]
    DeclaredSize { declared: u32, len: usize },
    #[error("block table at {offset} with {count} entries does not fit in {len} bytes")]
    BlockTable { offset: i64, count: i32, len: usize },
    #[error("block {index} ({kind}) at {offset} with {size} bytes does not fit in {len} bytes")]
    BlockRange { index: usize, kind: FourCC, offset: i64, size: u32, len: usize },
    #[error("blocks add up to {total} bytes, more than the {len} bytes of the file")]
    Overlap { total: u64, len: usize },
    #[error("blocks of {total} bytes cannot be written in one resource (at most {max})")]
    TooLarge { total: u64, max: u64 },
    #[error("no {0} block")]
    MissingBlock(FourCC),
    #[error("no block {index}, the resource has {count}")]
    NoBlock { index: usize, count: usize },
    #[error("RERL entries at {offset} with {count} entries do not fit in {len} bytes")]
    RerlTable { offset: u32, count: u32, len: usize },
    #[error("RERL entry {index}: {reason}")]
    RerlName { index: usize, reason: &'static str },
}

pub type Result<T> = std::result::Result<T, ResourceError>;
