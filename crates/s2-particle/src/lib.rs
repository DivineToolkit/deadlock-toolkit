//! Source 2 compiled particle systems (`vpcf_c`): the DATA block read and written byte for byte, its format
//! version and the engine's converters from older ones, function lists, children and references, and the side blocks
//! derived from them; with the `schema` feature, the engine's class table, a schema-checked view, typed values and
//! defaults.

pub mod convert;
mod error;
mod file;
mod format;
#[cfg(feature = "schema")]
pub mod schema;
mod side;
pub mod snapshot;
#[cfg(feature = "schema")]
pub mod typed;
#[cfg(feature = "schema")]
pub mod validate;
mod view;

pub use error::{Error, Result};
pub use file::{Limits, ParticleFile, MAX_HEAP};
pub use format::{Format, LATEST};
pub use side::{particle_data, ParticleData, RED2_PARTICLE_DATA_FROM};
pub use view::{Child, Entry, Function, List, Reference, System, BEHAVIOR_VERSION, DEFINITION_CLASS};
