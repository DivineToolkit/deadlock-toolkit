//! Source 2 compiled particle systems (`vpcf_c`): the DATA block read and written byte for byte, its format
//! version, function lists, children and references; with the `schema` feature, the engine's class table, a
//! schema-checked view, typed values and defaults.

mod error;
mod file;
mod format;
#[cfg(feature = "schema")]
pub mod schema;
#[cfg(feature = "schema")]
pub mod typed;
mod view;

pub use error::{Error, Result};
pub use file::{Limits, ParticleFile, MAX_HEAP};
pub use format::{Format, LATEST};
pub use view::{Child, Entry, Function, List, Reference, System, DEFINITION_CLASS};
