/// What a simulation may use at most. Change the fields of the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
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
    #[error("the effect has no system {0}")]
    NoSystem(usize),
    #[error("the effect starts more than {0} systems")]
    TooManySystems(usize),
    #[error("the effect's children go down more than {0} systems")]
    TooDeep(usize),
}
