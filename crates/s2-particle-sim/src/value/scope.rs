use s2_particle::List;

use crate::attribute::AttributeSet;
use crate::point::ControlPoints;
use crate::random::Random;
use crate::step::Time;
use crate::store::Particles;

/// What inputs are evaluated against. The contexts functions get are scopes, so a class passes its `cx`.
pub trait Scope {
    fn now(&self) -> Now<'_>;
    fn random(&mut self) -> &mut Random;
}

/// The system at the moment of an evaluation.
#[derive(Debug, Clone, Copy)]
pub struct Now<'a> {
    pub particles: &'a Particles,
    pub points: &'a ControlPoints,
    pub time: &'a Time,
    pub random: &'a Random,
    pub birth: Birth,
}

/// Which particles are being initialized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Birth {
    /// The first of them.
    pub first: usize,
    /// How many the system emitted before them.
    pub emitted: i32,
}

/// What reading a function's inputs needs and finds out.
#[derive(Debug, Clone)]
pub(crate) struct Setup {
    #[expect(dead_code, reason = "for the kinds that read differently in an initializer")]
    pub(crate) list: List,
    #[expect(dead_code, reason = "for the kinds that changed with a version")]
    pub(crate) behavior_version: i64,
    /// The next free random integer; an input that needs one takes it.
    pub(crate) slot: usize,
    pub(crate) reads: AttributeSet,
    /// Read as the value at creation.
    pub(crate) initial: AttributeSet,
    /// What the input read last does that is not proven.
    pub(crate) unproven: Option<&'static str>,
}

impl Setup {
    pub(crate) fn new(list: List, behavior_version: i64, slot: usize) -> Setup {
        Setup { list, behavior_version, slot, reads: AttributeSet::EMPTY, initial: AttributeSet::EMPTY, unproven: None }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::sync::Arc;

    use super::*;
    use crate::attribute::Attribute;
    use crate::store::{Cell, Masks};
    use crate::tables::Tables;

    /// A system without functions.
    pub(crate) struct Still {
        pub(crate) particles: Particles,
        pub(crate) points: ControlPoints,
        pub(crate) time: Time,
        pub(crate) random: Random,
        pub(crate) birth: Birth,
    }

    impl Still {
        /// Particles with ids 0, 1, 2 and so on, and a column for every attribute.
        pub(crate) fn new(count: usize) -> Still {
            let all = Attribute::all().fold(AttributeSet::EMPTY, AttributeSet::with);
            let mut particles = Particles::new(64, Masks { live: all, written: all, initial: all }, |_| Cell::Int(0));
            for i in particles.create(count) {
                particles.set(Attribute::ID, i, Cell::Int(i as i32));
            }
            Still {
                particles,
                points: ControlPoints::default(),
                time: Time::default(),
                random: Random::new(Arc::new(Tables::substitute()), 7),
                birth: Birth::default(),
            }
        }
    }

    impl Scope for Still {
        fn now(&self) -> Now<'_> {
            Now { particles: &self.particles, points: &self.points, time: &self.time, random: &self.random, birth: self.birth }
        }

        fn random(&mut self) -> &mut Random {
            &mut self.random
        }
    }
}
