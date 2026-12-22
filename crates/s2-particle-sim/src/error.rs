/// What a simulation may use at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Particles alive at once.
    pub max_particles: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_particles: 65_536 }
    }
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SimError {
    #[error(transparent)]
    File(#[from] s2_particle::Error),
    #[error(transparent)]
    Value(#[from] s2_particle::typed::ValueError),
    #[error("the system may hold {wanted} particles, more than the limit of {limit}")]
    TooManyParticles { wanted: usize, limit: usize },
    #[error("there is no file for {0}")]
    NoFile(String),
    #[error("{0} is not a function of the system")]
    NotAFunction(s2_kv3::Path),
    #[error("the effect starts more than {0} systems")]
    TooManySystems(usize),
    #[error("the effect's children go down more than {0} systems")]
    TooDeep(usize),
}
