//! Source 2 compiled materials (`vmat_c`): DATA read as a typed `MaterialResourceData_t`, written back byte for
//! byte, and edited the way the material compiler writes: values in its number encoding, items in its order, RERL
//! and RED2's child list kept in step with the texture params. Dynamic expressions are kept as opaque bytes.
//!
//! The engine reads only DATA (`materialsystem2`); RED2 is the compiler's dependency record and INSG is read by no
//! engine module, so both are kept as they are apart from the child list.

pub mod alpha;
mod edit;
mod error;
pub mod expr;
mod kind;
mod material;
#[cfg(feature = "shader")]
pub mod shader;
#[cfg(test)]
mod testutil;

pub use edit::{texture_ref, TextureOrigin, MAX_EXPRESSION, MAX_ITEMS};
pub use error::{Error, Result};
pub use kind::{name_order, shader_stem, Kind, Param, Value, ValueType};
pub use material::{Limits, Material, MAX_BYTES};
