use s2_particle::typed::{FloatInput, FloatSource};

use super::kinds::float_source_name;
use crate::attribute::{Attribute, AttributeSet};
use crate::math::finite;
use crate::random::Random;
use crate::store::Particles;

/// A float input, ready to evaluate.
#[derive(Debug, Clone, PartialEq)]
pub enum FloatValue {
    Literal(f32),
    /// An even draw between `min` and `max`; the engine ignores the input's map.
    Random {
        min: f32,
        max: f32,
        sign_flip: bool,
        mode: RandomMode,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RandomMode {
    /// One value for the life of a particle, from its id and the integer the system drew for this input.
    Constant { slot: usize },
    /// A new value at every evaluation, shared by four neighbours.
    Varying,
}

impl FloatValue {
    /// `slot` is the next free integer; an input that needs one takes it. The error names the kind not evaluated.
    pub(crate) fn new(input: &FloatInput, slot: &mut usize) -> Result<FloatValue, String> {
        match &input.source {
            FloatSource::Literal(v) => Ok(FloatValue::Literal(finite(*v))),
            FloatSource::Random { min, max, mode, sign_flip, .. } => {
                let mode = match mode.value {
                    0 => {
                        *slot += 1;
                        RandomMode::Constant { slot: *slot - 1 }
                    }
                    1 => RandomMode::Varying,
                    _ => return Err(format!("{} in mode {}", float_source_name(&input.source), mode.value)),
                };
                Ok(FloatValue::Random { min: finite(*min), max: finite(*max), sign_flip: *sign_flip, mode })
            }
            other => Err(float_source_name(other).to_owned()),
        }
    }

    pub fn literal(&self) -> Option<f32> {
        match self {
            FloatValue::Literal(v) => Some(*v),
            FloatValue::Random { .. } => None,
        }
    }

    /// The attributes an evaluation reads.
    pub fn reads(&self) -> AttributeSet {
        match self {
            FloatValue::Literal(_) => AttributeSet::EMPTY,
            FloatValue::Random { .. } => Attribute::ID.set(),
        }
    }

    /// The value for the system as a whole.
    pub fn collection(&self, random: &mut Random) -> f32 {
        self.draw(random, 0)
    }

    /// Starts reading at particle `first`; a varying input draws now, as the engine's set-up does.
    pub fn reader(&self, random: &mut Random, first: usize) -> FloatReader<'_> {
        let held = match self {
            FloatValue::Random { mode: RandomMode::Varying, .. } => self.draw(random, 0),
            _ => 0.0,
        };
        FloatReader { value: self, block: first / 4, held }
    }

    // `908E0`
    fn draw(&self, random: &mut Random, id: i32) -> f32 {
        let (min, max, sign_flip, mode) = match self {
            FloatValue::Literal(v) => return *v,
            FloatValue::Random { min, max, sign_flip, mode } => (*min, *max, *sign_flip, *mode),
        };
        let (r, flip) = match mode {
            RandomMode::Constant { slot } => {
                let i = id.wrapping_add(random.salt()).wrapping_add(random.slot(slot)).wrapping_add(random.seed());
                (random.at(i), sign_flip && random.at(i.wrapping_add(37)) < 0.5)
            }
            RandomMode::Varying => (random.query(), sign_flip && random.query() < 0.5),
        };
        let v = (r * (max - min) + min).max(min.min(max)).min(min.max(max));
        if flip {
            0.0 - v
        } else {
            v
        }
    }
}

/// Reads a float input for one particle after another, in index order.
#[derive(Debug, Clone)]
pub struct FloatReader<'v> {
    value: &'v FloatValue,
    block: usize,
    held: f32,
}

impl FloatReader<'_> {
    pub fn at(&mut self, random: &mut Random, particles: &Particles, i: usize) -> f32 {
        match self.value {
            FloatValue::Literal(v) => *v,
            FloatValue::Random { mode: RandomMode::Constant { .. }, .. } => self.value.draw(random, particles.int(Attribute::ID, i)),
            FloatValue::Random { mode: RandomMode::Varying, .. } => {
                if i / 4 != self.block {
                    self.block = i / 4;
                    self.held = self.value.draw(random, 0);
                }
                self.held
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::store::{Cell, Masks};
    use crate::tables::Tables;

    fn random(seed: u32) -> Random {
        Random::new(Arc::new(Tables::substitute()), seed)
    }

    fn uniform(min: f32, max: f32, sign_flip: bool, mode: RandomMode) -> FloatValue {
        FloatValue::Random { min, max, sign_flip, mode }
    }

    fn with_ids(ids: &[i32]) -> Particles {
        let mut p = Particles::new(64, Masks { live: Attribute::ID.set(), ..Masks::default() }, |_| Cell::Int(0));
        for (i, id) in p.create(ids.len()).zip(ids) {
            p.set(Attribute::ID, i, Cell::Int(*id));
        }
        p
    }

    #[test]
    fn constant_draws_by_id_seed_salt_and_slot() {
        let t = Tables::substitute();
        let mut r = random(100);
        r.draw_slots(1);
        r.salt = 17;
        let slot = (t.random(100) * -2_147_483_648.0) as i32;
        let v = uniform(2.0, 6.0, false, RandomMode::Constant { slot: 0 });
        let p = with_ids(&[5, 900]);
        let mut reader = v.reader(&mut r, 0);
        for (i, id) in [5, 900].into_iter().enumerate() {
            let expected = t.random(slot.wrapping_add(id + 17 + 100)) * 4.0 + 2.0;
            assert_eq!(reader.at(&mut r, &p, i), expected);
            assert_eq!(reader.at(&mut r, &p, i), expected);
        }
        assert_eq!(v.collection(&mut r), t.random(slot.wrapping_add(117)) * 4.0 + 2.0);
        assert_eq!(r.queries(), 1);
    }

    #[test]
    fn varying_draws_once_for_four_neighbours() {
        let t = Tables::substitute();
        let mut r = random(7);
        let v = uniform(0.0, 1.0, false, RandomMode::Varying);
        let p = with_ids(&[0; 10]);
        let mut reader = v.reader(&mut r, 2);
        let got: Vec<f32> = (2..10).map(|i| reader.at(&mut r, &p, i)).collect();
        let [a, b, c] = [7, 8, 9].map(|i| t.random(i));
        assert_eq!(got, [a, a, b, b, b, b, c, c]);
        assert_eq!(r.queries(), 3);
    }

    #[test]
    fn the_sign_flip_takes_the_entry_37_further_or_the_next_draw() {
        let t = Tables::substitute();
        for seed in 0..64 {
            let mut r = random(seed);
            r.slots_for_test(&[0]);
            let i = seed as i32;
            let v = uniform(1.0, 1.0, true, RandomMode::Constant { slot: 0 }).collection(&mut r);
            assert_eq!(v, if t.random(i + 37) < 0.5 { -1.0 } else { 1.0 });
            let v = uniform(1.0, 1.0, true, RandomMode::Varying).collection(&mut r);
            assert_eq!(v, if t.random(i + 1) < 0.5 { -1.0 } else { 1.0 });
        }
    }

    #[test]
    fn a_reversed_range_stays_inside() {
        let mut r = random(3);
        for _ in 0..200 {
            let v = uniform(5.0, -1.0, false, RandomMode::Varying).collection(&mut r);
            assert!((-1.0..=5.0).contains(&v));
        }
    }
}
