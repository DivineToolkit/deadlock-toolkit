// Holds each particle of a chain near a length from the one before it.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RopeSpringConstraint", list: List::Constraints, engine: &[0xF1690, 0xF0EF0, 0xF1250], notes: &[], build };

struct RopeSpring {
    rest: FloatValue,
    /// Parts of the rest length.
    min: FloatValue,
    max: FloatValue,
    /// Below 0 the length is the average one the chain was born with.
    initial: FloatValue,
    rate: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::constraint(RopeSpring {
        rest: b.float_input("m_flRestLength")?,
        min: b.float_input("m_flMinDistance")?,
        max: b.float_input("m_flMaxDistance")?,
        rate: b.float("m_flAdjustmentScale")?,
        initial: b.float_input("m_flInitialRestingLength")?,
    }))
}

/// The length kept from frame to frame; -1 until there is one.
#[derive(Debug, Clone)]
struct Length(f32);

impl Default for Length {
    fn default() -> Self {
        Length(-1.0)
    }
}

/// The distances from each place to the next, over the number of places (`F0EF0`).
fn average(places: impl Iterator<Item = Vec3>) -> f32 {
    let (mut last, mut sum, mut count) = (None::<Vec3>, 0.0, 0);
    for p in places {
        if let Some(last) = last {
            let [x, y, z] = math::sub(last, p);
            sum += ((y * y + z * z) + x * x).sqrt();
        }
        last = Some(p);
        count += 1;
    }
    sum / count as f32
}

/// Brings `at` to between `min` and `max` of `from`: the part `by` of the way there.
fn push(at: Vec3, from: Vec3, [min, max]: [f32; 2], by: f32) -> Vec3 {
    let d = math::sub(at, from);
    let length = ((d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]).sqrt();
    let wanted = if length <= max {
        if min <= length {
            return [0.0; 3];
        }
        min
    } else {
        max
    };
    let per = 1.0 / if length > f32::EPSILON { length } else { f32::EPSILON };
    math::scale(math::scale(math::scale(d, per), wanted - length), by)
}

/// One walk along the chain. A particle whose force scale is 0 stays; the other of its pair takes the whole way.
fn pull(at: &mut [Vec3], free: &[bool], between: [f32; 2], by: f32) {
    let mut before_free = false;
    for (i, free) in free.iter().enumerate().take(at.len()) {
        let last = i.saturating_sub(1);
        let (Some(&now), Some(&from)) = (at.get(i), at.get(last)) else { break };
        let way = push(now, from, between, by);
        let (own, other) = match (*free, before_free) {
            (false, false) => (None, None),
            (false, true) => (None, Some(way)),
            // The first of the chain goes the other way, from itself.
            (true, false) => (Some(if i == 0 { way.map(|c| -c) } else { way }), None),
            (true, true) => (Some(math::scale(way, 0.5)), Some(math::scale(way, 0.5))),
        };
        if let (Some(own), Some(p)) = (own, at.get_mut(i)) {
            *p = math::add(*p, own);
        }
        if let (Some(other), Some(p)) = (other, at.get_mut(last)) {
            *p = math::sub(from, other);
        }
        before_free = *free;
    }
}

impl Constraint for RopeSpring {
    type State = Length;

    fn access(&self) -> Access {
        let position = Attribute::POSITION.set();
        Access { reads: position | Attribute::FORCE_SCALE.set(), initial: position, ..Access::default() }
    }

    fn enforce(&self, length: &mut Length, cx: &mut StepCx) -> bool {
        let rest = self.rest.collection(cx);
        let min = self.min.collection(cx);
        let max = self.max.collection(cx);
        let mut born = self.initial.collection(cx);
        let count = cx.particles.len();
        if born < 0.0 {
            if length.0 == -1.0 && count > 0 {
                length.0 = average((0..count).map(|i| cx.particles.initial_vector(Attribute::POSITION, i)));
            }
            born = length.0;
        } else {
            length.0 = born;
        }
        let kept = born * rest;
        // A long frame is left alone.
        if cx.time.dt <= 0.1 {
            let mut at: Vec<Vec3> = (0..count).map(|i| cx.particles.vector(Attribute::POSITION, i)).collect();
            let free: Vec<bool> = (0..count).map(|i| cx.particles.float(Attribute::FORCE_SCALE, i) != 0.0).collect();
            pull(&mut at, &free, [min * kept, max * kept], cx.time.dt * self.rate);
            for (i, p) in at.into_iter().enumerate() {
                cx.particles.set_vector(Attribute::POSITION, i, p);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAIN: [Vec3; 3] = [[0.0; 3], [4.0, 0.0, 0.0], [4.0, 1.0, 0.0]];

    // F0EF0: two steps of 4 and 1 over three places.
    #[test]
    fn the_born_length_is_the_steps_over_the_count() {
        assert_eq!(average(CHAIN.into_iter()), 5.0 / 3.0);
        assert_eq!(average(CHAIN.into_iter().take(1)), 0.0);
    }

    // F1500 to F1640
    #[test]
    fn a_free_pair_meets_halfway_one_after_the_other() {
        let mut at = CHAIN;
        pull(&mut at, &[true; 3], [2.0, 2.0], 1.0);
        // The first pair closes from 4 to 2, then the second opens from where the middle now is.
        assert_eq!(at[0], [1.0, 0.0, 0.0]);
        let d = math::sub(at[2], at[1]);
        assert!((((d[0] * d[0]) + (d[1] * d[1])).sqrt() - 2.0).abs() < 1e-5);
    }

    #[test]
    fn a_pinned_particle_stays_and_the_other_takes_the_whole_way() {
        let mut at = CHAIN;
        pull(&mut at, &[false, true, false], [2.0, 2.0], 0.5);
        assert_eq!(at[0], CHAIN[0]);
        // Half the way to 2 from 4, then half the way back to 2 from the pinned third.
        let second = [3.0, 0.0, 0.0];
        let way = math::sub(at[1], second);
        assert!(way[0] < 0.0 && way[1] < 0.0 && at[2] == CHAIN[2]);
        let mut held = CHAIN;
        pull(&mut held, &[false; 3], [2.0, 2.0], 1.0);
        assert_eq!(held, CHAIN);
    }

    #[test]
    fn within_both_bounds_nothing_moves() {
        let mut at = CHAIN;
        pull(&mut at, &[true; 3], [0.5, 10.0], 1.0);
        assert_eq!(at, CHAIN);
        pull(&mut [], &[], [1.0, 1.0], 1.0);
    }
}
