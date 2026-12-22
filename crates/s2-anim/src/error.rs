use s2_resource::FourCC;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Resource(#[from] s2_resource::ResourceError),
    #[error(transparent)]
    Kv3(#[from] s2_kv3::Error),
    #[error("no {0} block")]
    MissingBlock(FourCC),
    #[error("{0} is missing")]
    Missing(String),
    #[error("{path} is missing or not {want}")]
    Field { path: String, want: &'static str },
    #[error("{what}: {len}, but {other} has {expected}")]
    Count { what: &'static str, len: usize, other: &'static str, expected: usize },
    #[error("bone {bone} names parent {parent}, not -1 or a bone before it")]
    Parent { bone: usize, parent: i64 },
    #[error("{what}: {len}, at most {max} allowed")]
    TooLarge { what: &'static str, len: u64, max: u64 },
    #[error("frame {frame} of a clip with {frames} frames")]
    Frame { frame: u32, frames: u32 },
    #[error("track {track} of a clip with {tracks} tracks")]
    Track { track: usize, tracks: usize },
    #[error("frame {frame} has no offset in m_compressedPoseOffsets ({offsets} offsets)")]
    NoOffset { frame: u32, offsets: usize },
    #[error("m_compressedPoseData ends before track {track} of frame {frame}")]
    Truncated { track: usize, frame: u32 },
    #[error("percentage {0} gives a frame past the clip's end")]
    Percent(f32),
    #[error("{0} is not read by this version")]
    Unsupported(&'static str),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
