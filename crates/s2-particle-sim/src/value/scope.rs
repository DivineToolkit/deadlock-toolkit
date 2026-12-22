use s2_particle::List;

use crate::attribute::{Attribute, AttributeSet};
use crate::point::{ControlPoints, POINTS};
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
    pub(crate) list: List,
    pub(crate) behavior_version: i64,
    /// The next free random integer; an input that needs one takes it.
    pub(crate) slot: usize,
    pub(crate) reads: AttributeSet,
    /// Read as the value at creation.
    pub(crate) initial: AttributeSet,
    /// What the input read last does that is not proven.
    pub(crate) unproven: Vec<&'static str>,
}

impl Setup {
    /// An initializer reads what a particle was created with from the particle itself.
    pub(crate) fn initializing(&self) -> bool {
        self.list == List::Initializers
    }

    /// An attribute an input names, noted as read; `None` for one the engine does not have.
    pub(crate) fn attribute(&mut self, index: i64, initial: bool) -> Option<Attribute> {
        let a = Attribute::new(index);
        let set = a.map_or(AttributeSet::EMPTY, Attribute::set);
        if initial {
            self.initial |= set;
        } else {
            self.reads |= set;
        }
        if a.is_none() {
            self.unproven.push("an attribute the engine does not have counts as 0");
        }
        a
    }

    /// The engine does not check a control point's number (`BB2D0`).
    pub(crate) fn point(index: i64) -> usize {
        index.clamp(0, POINTS as i64 - 1) as usize
    }

    pub(crate) fn new(list: List, behavior_version: i64, slot: usize) -> Setup {
        Setup { list, behavior_version, slot, reads: AttributeSet::EMPTY, initial: AttributeSet::EMPTY, unproven: Vec::new() }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::sync::Arc;

    use super::*;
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
