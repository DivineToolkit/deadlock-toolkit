//! The schema-checked view: typed field values, defaults, and edits that keep the file loadable (feature `schema`).

mod colors;
mod defaults;
mod edit;
mod error;
mod kv;
mod object;
mod value;

pub use colors::{ColorSite, ColorValue, TINT_RGB};
pub use defaults::{default_node, DefaultSource};
pub use error::ValueError;
pub use object::{Effective, FieldRef, ObjectMut, ObjectRef};
pub use value::{Color, Curve, CurveKey, EnumValue, FloatInput, FloatMap, FloatSource, Gradient, GradientStop, ModelInput, TransformInput, Value, VecInput};
