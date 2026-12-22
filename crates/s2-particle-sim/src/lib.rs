//! Plays Source 2 particle systems (`vpcf_c`) by the engine's own rules.
//!
//! The engine's random table is not part of this crate: [`Tables::from_particles_dll`] reads it from an installed game.

#![forbid(unsafe_code)]

// Class files name this crate as a user would, so that one can also be compiled on its own.
extern crate self as s2_particle_sim;

mod attribute;
pub mod math;
mod random;
mod store;
pub mod tables;

pub use attribute::{Attribute, AttributeKind, AttributeSet, ATTRIBUTES};
pub use math::Reciprocal;
pub use random::Random;
pub use store::{Cell, Particles, MAX_PARTICLES};
pub use tables::{Source, Tables};
