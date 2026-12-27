use s2_kv3::{Path, WireType};

/// Why a file did not read or write as a particle system.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error(transparent)]
    Resource(#[from] s2_resource::ResourceError),
    #[error(transparent)]
    Kv3(#[from] s2_kv3::Error),
    #[error("resource version {0}: the particle loader reads only version 1")]
    ResourceVersion(u16),
    #[error("the DATA block is a {0:?}, not an object")]
    RootNotObject(WireType),
    #[error("the root `_class` is {0:?}, not \"CParticleSystemDefinition\"")]
    RootClass(Option<String>),
    #[error("{path} is a {ty:?}, not a list")]
    NotAList { path: Path, ty: WireType },
    #[error("{path} is a {ty:?}, not an object or null")]
    NotAnObject { path: Path, ty: WireType },
    #[error("{path} has no `_class` string, so the engine refuses the whole file")]
    MissingClass { path: Path },
    #[error("{}", unconvertible(.0))]
    Unconvertible(crate::Format),
    #[error("converting vpcf{from} at {path}: {reason}")]
    Conversion { from: u8, path: Path, reason: &'static str },
    #[error("the bytes are no part: {0}")]
    NotAPart(&'static str),
    #[error("the name {0:?} contains a NUL byte, which no file can hold")]
    NulInName(String),
    #[error("there is no file {0}")]
    NoFile(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a format cannot be upgraded.
pub(crate) fn unconvertible(format: &crate::Format) -> String {
    match format {
        crate::Format::Unknown(_) => {
            format!("{format}: the game is newer than this version of the tool, which knows the particle formats up to {}", crate::Format::CURRENT)
        }
        _ => format!("the engine has no conversion from {format} to the current format, so it refuses the whole file"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_name_the_place() {
        let path = Path::root().key("m_Operators").index(2);
        assert_eq!(Error::MissingClass { path }.to_string(), "m_Operators[2] has no `_class` string, so the engine refuses the whole file");
        let unknown = Error::Unconvertible(crate::Format::Unknown(s2_kv3::Guid([0xab; 16]))).to_string();
        assert!(unknown.ends_with("the game is newer than this version of the tool, which knows the particle formats up to vpcf67"), "{unknown}");
        assert!(Error::Unconvertible(crate::Format::Vpcf(60)).to_string().contains("no conversion from vpcf60"));
        assert_eq!(Error::ResourceVersion(0).to_string(), "resource version 0: the particle loader reads only version 1");
    }
}
