use std::ops::Range;

use s2_particle::typed::{EnumValue, FloatInput, FloatSource};

use super::kinds::float_source_name;
use super::scope::{Now, Scope, Setup};
use crate::attribute::Attribute;
use crate::math::finite;
use crate::random::Random;

/// A float input, ready to evaluate. Whether it is a number, a draw or follows the particle is its own business.
#[derive(Debug, Clone, PartialEq)]
pub struct FloatValue {
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Literal(f32),
    Random(Draw),
}

impl From<f32> for FloatValue {
    fn from(v: f32) -> Self {
        FloatValue { kind: Kind::Literal(v) }
    }
}

impl FloatValue {
    /// The error names the kind not evaluated.
    pub(crate) fn new(input: &FloatInput, setup: &mut Setup) -> Result<FloatValue, String> {
        let kind = match &input.source {
            FloatSource::Literal(v) => Kind::Literal(finite(*v)),
            FloatSource::Random { min, max, mode, sign_flip, .. } => {
                let mode = Mode::new(mode, setup).ok_or_else(|| format!("{} in mode {}", float_source_name(&input.source), mode.value))?;
                Kind::Random(Draw { min: finite(*min), max: finite(*max), sign_flip: *sign_flip, mode })
            }
            other => return Err(float_source_name(other).to_owned()),
        };
        Ok(FloatValue { kind })
    }

    /// The value of an input that is a plain number.
    pub fn literal(&self) -> Option<f32> {
        match self.kind {
            Kind::Literal(v) => Some(v),
            Kind::Random(_) => None,
        }
    }

    /// The value for the system as a whole.
    pub fn collection(&self, cx: &mut impl Scope) -> f32 {
        match &self.kind {
            Kind::Literal(v) => *v,
            Kind::Random(d) => d.collection(cx.random()),
        }
    }

    /// Starts reading for the particles of a range. Make every reader before the loop, in the order the engine sets its
    /// inputs up: a varying input takes all its draws here (`5AE40`).
    pub fn reader(&self, cx: &mut impl Scope, particles: Range<usize>) -> FloatReader<'_> {
        let end = particles.end.min(cx.now().particles.len());
        FloatReader(match &self.kind {
            Kind::Literal(v) => Reading::Same(*v),
            Kind::Random(d) if d.mode == Mode::Varying => {
                let blocks = if particles.start < end { (end - 1) / 4 - particles.start / 4 + 1 } else { 0 };
                Reading::Varying { draw: d, block: particles.start / 4, query: cx.random().reserve(blocks * d.queries()) }
            }
            Kind::Random(_) => Reading::Each(self),
        })
    }

    fn particle(&self, now: &Now<'_>, i: usize) -> f32 {
        match &self.kind {
            Kind::Literal(v) => *v,
            Kind::Random(d) => d.constant(now.random, now.particles.int(Attribute::ID, i)),
        }
    }
}

/// Reads a float input for one particle after another. It sees attributes as they are when it is asked, so ask before
/// writing what the input may read.
#[derive(Debug, Clone)]
pub struct FloatReader<'v>(Reading<'v>);

#[derive(Debug, Clone)]
enum Reading<'v> {
    Same(f32),
    Each(&'v FloatValue),
    /// One draw for each four neighbours from `block` on.
    Varying {
        draw: &'v Draw,
        block: usize,
        query: i32,
    },
}

impl FloatReader<'_> {
    pub fn at(&self, cx: &impl Scope, i: usize) -> f32 {
        match &self.0 {
            Reading::Same(v) => *v,
            Reading::Each(v) => v.particle(&cx.now(), i),
            Reading::Varying { draw, block, query } => {
                let past = (i / 4).saturating_sub(*block) * draw.queries();
                draw.varying(cx.now().random, query.wrapping_add(past as i32))
            }
        }
    }
}

/// An even draw between `min` and `max`; the engine ignores the input's map (`908E0`).
#[derive(Debug, Clone, PartialEq)]
struct Draw {
    min: f32,
    max: f32,
    sign_flip: bool,
    mode: Mode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// One value for the life of a particle, from its id and the integer the system drew for this input.
    Constant { slot: usize },
    /// A new value at every evaluation, shared by four neighbours.
    Varying,
}

impl Mode {
    fn new(mode: &EnumValue, setup: &mut Setup) -> Option<Mode> {
        let mode = match mode.value {
            0 => {
                setup.slot += 1;
                Mode::Constant { slot: setup.slot - 1 }
            }
            1 => Mode::Varying,
            _ => return None,
        };
        setup.reads |= Attribute::ID.set();
        Some(mode)
    }
}

impl Draw {
    /// What one varying draw moves the query counter by.
    fn queries(&self) -> usize {
        1 + usize::from(self.sign_flip)
    }

    fn collection(&self, random: &mut Random) -> f32 {
        match self.mode {
            Mode::Constant { .. } => self.constant(random, 0),
            Mode::Varying => {
                let query = random.reserve(self.queries());
                self.varying(random, query)
            }
        }
    }

    fn constant(&self, random: &Random, id: i32) -> f32 {
        let Mode::Constant { slot } = self.mode else { return 0.0 };
        let i = id.wrapping_add(random.salt()).wrapping_add(random.slot(slot)).wrapping_add(random.seed());
        self.map(random.at(i), self.sign_flip && random.at(i.wrapping_add(37)) < 0.5)
    }

    fn varying(&self, random: &Random, query: i32) -> f32 {
        self.map(random.drawn(query), self.sign_flip && random.drawn(query.wrapping_add(1)) < 0.5)
    }

    fn map(&self, r: f32, flip: bool) -> f32 {
        let (min, max) = (self.min, self.max);
        let v = (r * (max - min) + min).max(min.min(max)).min(min.max(max));
        if flip {
            0.0 - v
        } else {
            v
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::scope::testing::Still;
    use super::*;
    use crate::store::Cell;

    fn uniform(min: f32, max: f32, sign_flip: bool, mode: Mode) -> FloatValue {
        FloatValue { kind: Kind::Random(Draw { min, max, sign_flip, mode }) }
    }

    #[test]
    fn constant_draws_by_id_seed_salt_and_slot() {
        let mut s = Still::new(2);
        s.random.draw_slots(1);
        s.random.salt = 17;
        let slot = (s.random.at(7) * -2_147_483_648.0) as i32;
        let v = uniform(2.0, 6.0, false, Mode::Constant { slot: 0 });
        s.particles.set(Attribute::ID, 0, Cell::Int(5));
        s.particles.set(Attribute::ID, 1, Cell::Int(900));
        let reader = v.reader(&mut s, 0..2);
        for (i, id) in [5, 900].into_iter().enumerate() {
            let expected = s.random.at(slot.wrapping_add(id + 17 + 7)) * 4.0 + 2.0;
            assert_eq!([reader.at(&s, i), reader.at(&s, i)], [expected; 2]);
        }
        assert_eq!(v.collection(&mut s), s.random.at(slot.wrapping_add(24)) * 4.0 + 2.0);
        assert_eq!(s.random.queries(), 1);
    }

    // 5AE40
    #[test]
    fn varying_draws_once_for_four_neighbours_all_at_set_up() {
        let mut s = Still::new(10);
        let [a, b] = [uniform(0.0, 1.0, false, Mode::Varying), uniform(0.0, 1.0, true, Mode::Varying)];
        let (first, second) = (a.reader(&mut s, 2..10), b.reader(&mut s, 0..5));
        assert_eq!(s.random.queries(), 3 + 2 * 2);
        let r = |i: i32| s.random.at(7 + i);
        let got: Vec<f32> = (2..10).map(|i| first.at(&s, i)).collect();
        assert_eq!(got, [0, 0, 1, 1, 1, 1, 2, 2].map(r));
        let flipped = |i: i32| if r(i + 1) < 0.5 { 0.0 - r(i) } else { r(i) };
        assert_eq!([second.at(&s, 0), second.at(&s, 3), second.at(&s, 4)], [flipped(3), flipped(3), flipped(5)]);
        // A range that reaches past the last particle ends there.
        a.reader(&mut s, 9..usize::MAX);
        a.reader(&mut s, 10..20);
        assert_eq!(s.random.queries(), 8);
    }

    #[test]
    fn the_sign_flip_takes_the_entry_37_further_or_the_next_draw() {
        for k in 0..64 {
            let mut s = Still::new(0);
            s.random.slots_for_test(&[k]);
            let sign = |r: f32| if r < 0.5 { -1.0 } else { 1.0 };
            let v = uniform(1.0, 1.0, true, Mode::Constant { slot: 0 }).collection(&mut s);
            assert_eq!(v, sign(s.random.at(7 + k + 37)));
            s.random.reserve(k as usize);
            let v = uniform(1.0, 1.0, true, Mode::Varying).collection(&mut s);
            assert_eq!(v, sign(s.random.at(7 + k + 1)));
        }
    }

    #[test]
    fn a_reversed_range_stays_inside() {
        let mut s = Still::new(0);
        for _ in 0..200 {
            let v = uniform(5.0, -1.0, false, Mode::Varying).collection(&mut s);
            assert!((-1.0..=5.0).contains(&v));
        }
    }
}
