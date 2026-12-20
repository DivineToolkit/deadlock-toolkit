use s2_resource::FourCC;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Resource(#[from] s2_resource::ResourceError),
    #[error(transparent)]
    Kv3(#[from] s2_kv3::Error),
    #[error(transparent)]
    Edit(#[from] s2_kv3::EditError),
    #[error("resource version {0}, the game reads sounds of version 5 (older ones are a legacy layout not read here)")]
    Version(u16),
    #[error("no {0} block")]
    MissingBlock(FourCC),
    #[error("the size field is {field} but the blocks end at {end}, so the stream cannot be kept in place")]
    StreamOffset { field: u32, end: usize },
    #[error("{0} is missing or not a table")]
    NotTable(&'static str),
    #[error("{0} is missing or not a number")]
    Field(&'static str),
    #[error("{field} is {value}, out of range")]
    Range { field: &'static str, value: i128 },
    #[error("format {0:?} is not one the engine knows")]
    Format(String),
    #[error("{0} does not play in this build of the game, so it is not written")]
    Unplayable(crate::Format),
    #[error("a {0} container holds no stream of its own")]
    NotPlayable(String),
    #[error("MP3 stream: {0}")]
    Mp3(String),
    #[error("PCM stream: {0}")]
    Pcm(String),
    #[error("{field} in the header is {header} but the stream says {stream}; the engine would decode at the stream's value")]
    HeaderDisagrees { field: &'static str, header: u32, stream: u32 },
    #[error("loop: {0}")]
    Loop(String),
    #[error("{what}: {len}, at most {max} allowed")]
    TooLarge { what: &'static str, len: u64, max: u64 },
    #[error("decoding MP3 needs the decode feature")]
    NoDecoder,
    #[error("envelope: {0}")]
    Envelope(String),
    #[error("sound events: {0}")]
    Events(String),
    #[error("event {0:?} does not exist")]
    NoEvent(String),
    #[error("event {0:?} exists already")]
    EventExists(String),
    #[error("event {name:?} has the same hash as {other:?}, the engine would refuse it")]
    HashCollision { name: String, other: String },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
