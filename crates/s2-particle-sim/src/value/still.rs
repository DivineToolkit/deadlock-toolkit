use std::sync::Arc;

use super::scope::{Birth, Now, Scope, Setup};
use crate::attribute::{Attribute, AttributeSet};
use crate::point::ControlPoints;
use crate::random::Random;
use crate::step::Time;
use crate::store::{Cell, Masks, Particles};
use crate::tables::Tables;

/// A system without functions, to evaluate inputs in.
#[derive(Clone)]
pub(super) struct Still {
    pub(super) particles: Particles,
    pub(super) points: ControlPoints,
    pub(super) time: Time,
    pub(super) random: Random,
    pub(super) birth: Birth,
}

impl Still {
    /// Particles with ids 0, 1, 2 and so on, and a column for every attribute.
    pub(super) fn with_tables(count: usize, tables: Arc<Tables>) -> Still {
        let all = Attribute::all().fold(AttributeSet::EMPTY, AttributeSet::with);
        let mut particles = Particles::new(64, Masks { live: all, written: all, initial: all }, |_| Cell::Int(0));
        for i in particles.create(count) {
            particles.set(Attribute::ID, i, Cell::Int(i as i32));
        }
        Still { particles, points: ControlPoints::default(), time: Time::default(), random: Random::new(tables, 7), birth: Birth::default() }
    }

    /// A copy that has drawn the integers of the inputs read so far.
    pub(super) fn ready(&self, setup: &Setup) -> Still {
        let mut s = self.clone();
        s.random.draw_slots(setup.slot);
        s
    }

    #[cfg(test)]
    pub(super) fn new(count: usize) -> Still {
        Still::with_tables(count, Arc::new(Tables::substitute()))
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
