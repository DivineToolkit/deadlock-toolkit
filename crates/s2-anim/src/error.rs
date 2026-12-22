use s2_resource::FourCC;

#[derive(Debug, thiserror::Error)]
/// Why a file could not be read or written.
#[non_exhaustive]
pub enum Error {
    /// The resource container does not read.
    #[error(transparent)]
    Resource(#[from] s2_resource::ResourceError),
    /// A KV3 block does not decode or encode.
    #[error(transparent)]
    Kv3(#[from] s2_kv3::Error),
    /// The file lacks a block it needs.
    #[error("no {0} block")]
    MissingBlock(FourCC),
    /// A field is missing.
    #[error("{0} is missing")]
    Missing(String),
    /// A field has the wrong type or a value outside what is allowed.
    #[error("{path} is missing or not {want}")]
    Field { path: String, want: &'static str },
    /// Two counts that must agree do not.
    #[error("{what}: {len}, but {other} has {expected}")]
    Count { what: &'static str, len: usize, other: &'static str, expected: usize },
    /// A parent index is not -1 or a bone before this one.
    #[error("bone {bone} names parent {parent}, not -1 or a bone before it")]
    Parent { bone: usize, parent: i64 },
    /// A count past what the engine handles.
    #[error("{what}: {len}, at most {max} allowed")]
    TooLarge { what: &'static str, len: u64, max: u64 },
    /// A frame past the clip's end.
    #[error("frame {frame} of a clip with {frames} frames")]
    Frame { frame: u32, frames: u32 },
    /// A track past the clip's tracks.
    #[error("track {track} of a clip with {tracks} tracks")]
    Track { track: usize, tracks: usize },
    /// A frame without an offset.
    #[error("frame {frame} has no offset in m_compressedPoseOffsets ({offsets} offsets)")]
    NoOffset { frame: u32, offsets: usize },
    /// The pose data ends inside a frame.
    #[error("m_compressedPoseData ends before track {track} of frame {frame}")]
    Truncated { track: usize, frame: u32 },
    /// A percentage that lands past the clip.
    #[error("percentage {0} gives a frame past the clip's end")]
    Percent(f32),
    /// A pose or a track setting the encoder refuses.
    #[error("frame {frame}, track {track}: {reason}")]
    Pose { frame: usize, track: usize, reason: &'static str },
    /// Something this version does not read or write.
    #[error("{0} is not read by this version")]
    Unsupported(&'static str),
}

/// A result with [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;
