//! Source 2 compiled materials (`vmat_c`): DATA read as a typed `MaterialResourceData_t`, written back byte for
//! byte, and edited the way the material compiler writes: values in its number encoding, items in its order, RERL
//! and RED2's child list kept in step with the texture params. Dynamic expressions decode, encode and evaluate
//! ([`expr`]); [`alpha`] says what a colour texture's alpha means and plans the edits that make it show; [`packing`]
//! says which slots hold a normal and unpacks their texels; with the `shader` feature, `shader` reads what a shader
//! declares and `checks` holds a material against it.
//!
//! The engine reads only DATA (`materialsystem2`); RED2 is the compiler's dependency record and INSG is read by no
//! engine module, so both are kept as they are apart from the child list.

pub mod alpha;
#[cfg(feature = "shader")]
pub mod checks;
#[cfg(feature = "shader")]
mod combo;
mod edit;
mod error;
pub mod expr;
mod kind;
mod material;
pub mod packing;
#[cfg(feature = "shader")]
pub mod shader;
#[cfg(test)]
mod testutil;

#[cfg(feature = "shader")]
pub use combo::ComboIds;
pub use edit::{texture_ref, TextureOrigin, MAX_EXPRESSION, MAX_ITEMS};
pub use error::{Error, Result};
pub use kind::{name_order, shader_stem, Kind, Param, Value, ValueType};
pub use material::{Limits, Material, MAX_BYTES};
