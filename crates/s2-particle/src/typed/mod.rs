//! The schema-checked view: typed field values, defaults, and edits that keep the file loadable (feature `schema`).

mod colors;
#[cfg(test)]
mod colors_tests;
mod defaults;
mod edit;
mod error;
mod input;
mod kv;
mod list;
mod nested;
mod object;
mod part;
mod points;
mod sides;
mod value;
mod versions;

pub(crate) use colors::ColorIndex;
pub(crate) use sides::Sides;

pub use colors::{ColorSite, ColorValue, TINT_RGB};
pub use defaults::{default_node, DefaultSource};
pub use error::ValueError;
pub use input::{Bias, FloatInput, FloatMap, FloatSource, ModelInput, Noise, TransformInput, VecInput};
pub use nested::ObjectValue;
pub use object::{Effective, FieldRef, ObjectMut, ObjectRef};
pub use part::Part;
pub use points::{PointPlace, PointUse};
pub use value::{Color, Curve, CurveKey, EnumValue, Gradient, GradientStop, Value};
