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
    pub span: Span,
}

/// The particles the running function was called for; the readers of its inputs start there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The first of them.
    pub first: usize,
    /// Where float inputs end; past the last particle for all there are. Vector inputs always reach the last one.
    pub end: usize,
    /// Where the values that take time and no random numbers may end, because nobody asks for those behind.
    pub asked: usize,
    /// For an initializer, the number of the first among all the system emitted (`79792`).
    pub number: i32,
}

impl Default for Span {
    fn default() -> Self {
        Span { first: 0, end: usize::MAX, asked: usize::MAX, number: 0 }
    }
}

impl Span {
    /// The same number of particles from particle 0 on.
    pub(super) fn at_zero(self) -> Span {
        Span { first: 0, end: self.end - self.first.min(self.end), ..self }
    }
}

/// What reading a function's inputs needs and finds out.
#[derive(Debug, Clone)]
pub(crate) struct Setup {
    pub(crate) list: List,
    pub(crate) behavior_version: i64,
    /// The next random integer of the input being read; one that needs it takes it.
    pub(crate) slot: usize,
    pub(crate) reads: AttributeSet,
    /// Read as the value at creation.
    pub(crate) initial: AttributeSet,
    /// The attributes an initializer's float inputs point at without any map (`5AE40`).
    pub(crate) plain: AttributeSet,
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
            // An initializer reads it all the same, but the engine does not count it (`38CC90`, `3962C0`).
            if !self.initializing() {
                self.initial |= set;
            }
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
        Setup { list, behavior_version, slot, reads: AttributeSet::EMPTY, initial: AttributeSet::EMPTY, plain: AttributeSet::EMPTY, unproven: Vec::new() }
    }
}
