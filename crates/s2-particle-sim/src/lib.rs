//! Plays Source 2 particle systems (`vpcf_c`) by the engine's own rules: [`Program::build`] compiles a file and
//! reports by name what it cannot run, [`Sim::step`] simulates frames of any length as the game does, and
//! [`Sim::draw`] gives what each renderer shows in a frame: sprites, ropes and trails, cables, models, projections and
//! lights.
//!
//! The engine's random and noise tables are not part of this crate: [`Tables::from_particles_dll`] reads them from an
//! installed game.
//!
//! Public items hidden from this documentation are for tools and for authors of classes, and may change.

#![forbid(unsafe_code)]

// Class files name this crate as a user would, so that one can also be compiled on its own.
extern crate self as s2_particle_sim;

mod attribute;
mod bounds;
#[doc(hidden)]
pub mod coverage;
mod depth;
pub mod draw;
mod effect;
mod error;
#[doc(hidden)]
pub mod expression;
mod gate;
#[doc(hidden)]
pub mod math;
pub mod model;
mod needs;
mod neighbours;
#[doc(hidden)]
pub mod noise;
#[doc(hidden)]
pub mod op;
mod ops;
mod point;
mod program;
mod random;
mod report;
mod slots;
pub mod snapshot;
mod start;
mod step;
mod store;
pub mod tables;
pub mod traits;
mod tree;
mod usage;
#[doc(hidden)]
pub mod value;
pub mod world;

pub use attribute::{Attribute, AttributeKind, AttributeSet, ATTRIBUTES};
pub use effect::{ChildPoint, Effect, EffectLimits, EffectSystem};
pub use error::{Limits, SimError};
pub use math::Reciprocal;
pub use model::{ModelShape, Pose};
pub use needs::{Given, Need, NeedUse};
pub use ops::REGISTRY;
pub use point::{ControlPoint, ControlPoints, Transform, POINTS};
pub use program::{Definition, Program};
pub use random::Random;
pub use report::{ChildReport, FunctionReport, Reason, State, SystemReport};
pub use start::{Anchor, Configuration, Driver, Origin, Start, StartPoint};
pub use step::{Nested, Options, Seed, Sim, Stop, Time};
pub use store::{Cell, Particles, MAX_PARTICLES};
pub use tables::{Source, Tables};
pub use traits::Traits;
pub use tree::{Events, Parent};
pub use usage::{PointKind, PointUse};
pub use world::{View, World};
