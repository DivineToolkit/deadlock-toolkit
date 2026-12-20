use crate::{Kind, ValueType};

/// Why a material cannot be read, written or edited. A refused edit leaves the material unchanged.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Resource(#[from] s2_resource::ResourceError),
    #[error("KV3 block {block}: {source}")]
    Kv3 {
        block: &'static str,
        #[source]
        source: s2_kv3::Error,
    },
    #[error("the file has no {0} block")]
    MissingBlock(&'static str),
    #[error("block {index} is a null block")]
    NullBlock { index: usize },
    #[error("the file is {len} bytes, more than the {max} allowed")]
    TooLarge { len: usize, max: usize },
    /// DATA is not laid out as `MaterialResourceData_t`.
    #[error("DATA {at}: {reason}")]
    Shape { at: String, reason: &'static str },
    #[error("{kind} has no item named {name:?}")]
    NotFound { kind: Kind, name: String },
    #[error("{kind} has an item named {name:?} already")]
    Exists { kind: Kind, name: String },
    #[error("the file has no {0} list")]
    NoList(Kind),
    #[error("{kind} holds {want:?} values, not {got:?}")]
    WrongType { kind: Kind, want: ValueType, got: ValueType },
    #[error("{name:?}: {value} is not a finite number")]
    NotFinite { name: String, value: f32 },
    #[error("{0:?} is not a name a list item can have")]
    BadName(String),
    #[error("{path:?} is not a texture reference: {reason}")]
    TexturePath { path: String, reason: &'static str },
    #[error("a string with a NUL byte cannot be stored")]
    Nul,
    #[error("{name:?}: an expression of {len} bytes is longer than the engine keeps (65,535)")]
    ExpressionTooLong { name: String, len: usize },
    #[error("{0:?} is not a shader name (a .vfx file name without folders)")]
    BadShader(String),
    #[error("{kind} would hold more than {max} items")]
    TooMany { kind: Kind, max: usize },
    #[error("alpha: {0}")]
    Alpha(String),
    #[error("shader {name:?}: {reason}")]
    Shader { name: String, reason: String },
    #[cfg(feature = "shader")]
    #[error(transparent)]
    Vpk(#[from] s2_vpk::VpkError),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_name_the_list() {
        let e = Error::NotFound { kind: Kind::Float, name: "g_flX".into() };
        assert_eq!(e.to_string(), "m_floatParams has no item named \"g_flX\"");
        let e = Error::WrongType { kind: Kind::Texture, want: ValueType::Texture, got: ValueType::Int };
        assert_eq!(e.to_string(), "m_textureParams holds Texture values, not Int");
    }
}
