//! The value inputs functions read: floats, vectors and transforms that may differ per particle and per step.
//!
//! A class reads an input by its field's name when it is built and evaluates it while it runs, either once for the system
//! (`collection`) or through a reader for a range of particles. It never asks where the value comes from.

mod bias;
mod curve;
mod float;
mod gradient;
mod kinds;
mod map;
mod noise;
mod probe;
mod scope;
mod still;
mod style;
mod transform;
mod vector;

pub use float::{FloatReader, FloatValue};
pub(crate) use gradient::texels;
pub(crate) use kinds::{constant_draws, input_reads, walk_kinds, Kinds};
pub use map::OutputRemap;
pub(crate) use probe::probe_values;
pub(crate) use scope::Setup;
pub use scope::{Now, Scope, Span};
pub use style::LightStyle;
pub use transform::{AnyTransform, TransformValue};
pub use vector::{VectorReader, VectorValue};
