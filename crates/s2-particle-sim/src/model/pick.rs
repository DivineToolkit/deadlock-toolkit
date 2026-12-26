use super::Hitboxes;
use crate::math::{self, truncate, Vec3};
use crate::random::Random;

/// How often a class tries to find a place. Only [`Build::tries`](crate::op::Build::tries) makes one, and it notes that
/// the class picks.
#[derive(Debug, Clone, Copy, PartialEq)]
#[doc(hidden)]
pub struct Tries(pub(super) i32);

/// How a class picks places in hitboxes (`4F560`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pick {
    /// How many more places are tried for each particle; the best one counts.
    pub tries: Tries,
    /// The only hitbox, or the last one when there are fewer; any below 0.
    pub hitbox: i32,
    /// The part of each hitbox round its middle.
    pub scale: Vec3,
    /// How deep the places are below the surface of that part; 1 for all of it.
    pub shell: f32,
    /// Places farther this way are better, though chance has a say.
    pub bias: Vec3,
    /// Spreads the places instead of drawing them.
    pub even: bool,
    /// Takes larger hitboxes more often, whichever is wanted.
    pub by_volume: bool,
    /// What the bias looks from; also the place without hitboxes.
    pub from: Vec3,
}

/// A place in a hitbox.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picked {
    pub position: Vec3,
    pub hitbox: i32,
    pub relative: Vec3,
}

impl Pick {
    /// The place of one particle. `number` counts the evenly spread ones.
    pub fn pick(&self, hitboxes: &Hitboxes, random: &mut Random, number: &mut i32) -> Picked {
        let mut best = Picked { position: self.from, hitbox: 0, relative: [0.0; 3] };
        let Some(last) = hitboxes.now.len().checked_sub(1) else { return best };
        let (first, last) = usize::try_from(self.hitbox).map_or((0, last), |wanted| (wanted.min(last), wanted.min(last)));
        let high = self.scale.map(|s| s * 0.5 + 0.5);
        let low = high.map(|h| 1.0 - h);
        let tries = if self.bias.iter().any(|b| b.abs() >= 0.000_1) { self.tries.0.max(5) } else { self.tries.0 };
        let mut score = -1.0e20;
        for _ in 0..=tries.max(0) {
            let mut k = first + truncate((last - first + 1) as f32 * random.query()).max(0) as usize;
            if self.by_volume {
                let mut left = hitboxes.volume * random.query();
                for (i, b) in hitboxes.now.iter().enumerate() {
                    left -= b.volume;
                    k = i;
                    if left <= 0.0 {
                        break;
                    }
                }
            }
            let Some(hitbox) = hitboxes.now.get(k) else { continue };
            let drawn = if self.even {
                *number = number.wrapping_add(1);
                math::spread(random.seed().wrapping_add(number.wrapping_sub(1)))
            } else {
                // The seed counts twice.
                let q = random.reserve(3).wrapping_add(random.seed());
                [0, 1, 2].map(|j| random.drawn(q.wrapping_add(j)))
            };
            let mut relative: Vec3 = std::array::from_fn(|j| (high[j] - low[j]) * drawn[j] + low[j]);
            if self.shell != 1.0 {
                let axis = truncate(random.query() * 3.0).clamp(0, 2) as usize;
                let from_low = truncate(random.query() * 2.0) == 1;
                let depth = ((self.scale[axis] * self.shell) * 0.5) * random.query();
                relative[axis] = if from_low { depth + low[axis] } else { high[axis] - depth };
            }
            let position = hitbox.at(relative);
            let new = if tries > 1 {
                let [x, y, z] = math::mul(math::sub(position, self.from), self.bias);
                ((z + y) + x) + random.query() * 72.0
            } else {
                f32::MAX
            };
            if new > score {
                (score, best) = (new, Picked { position, hitbox: k as i32, relative });
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::model::Placed;
    use crate::point::Transform;
    use crate::tables::Tables;

    fn cubes(halves: &[f32]) -> Hitboxes {
        // Each 100 above the one before it.
        let cube = |(k, h): (usize, &f32)| {
            let transform = Transform { position: [0.0, 0.0, 100.0 * k as f32], ..Transform::IDENTITY };
            Placed { mins: [-h; 3], maxs: [*h; 3], transform, volume: 8.0 * h * h * h }
        };
        let now: Arc<[Placed]> = halves.iter().enumerate().map(cube).collect();
        Hitboxes { volume: now.iter().map(|b| b.volume).sum(), now, ..Hitboxes::default() }
    }

    const PLAIN: Pick = Pick { tries: Tries(0), hitbox: -1, scale: [1.0; 3], shell: 1.0, bias: [0.0; 3], even: false, by_volume: false, from: [7.0, 8.0, 9.0] };

    fn run(pick: Pick, hitboxes: &Hitboxes) -> (Picked, i32) {
        let mut random = Random::new(Arc::new(Tables::substitute()), 1);
        let picked = pick.pick(hitboxes, &mut random, &mut 0);
        (picked, random.queries())
    }

    #[test]
    fn even_places_count_on() {
        let mut random = Random::new(Arc::new(Tables::substitute()), 1);
        let mut number = 0;
        let pick = Pick { even: true, ..PLAIN };
        // 1 mirrored about the point is 1/2, 1/3 and 1/5; 2 is 1/4, 2/3 and 2/5.
        for relative in [[0.5, 1.0 / 3.0, 0.2], [0.25, 2.0 / 3.0, 0.4]] {
            let picked = pick.pick(&cubes(&[10.0]), &mut random, &mut number);
            assert!((0..3).all(|k| (picked.relative[k] - relative[k]).abs() < 1e-6), "{picked:?}");
            assert!((0..3).all(|k| (picked.position[k] - (relative[k] * 20.0 - 10.0)).abs() < 1e-4), "{picked:?}");
        }
        assert_eq!((number, random.queries()), (2, 2));
    }

    #[test]
    fn without_hitboxes_nothing_is_drawn() {
        let (picked, queries) = run(PLAIN, &cubes(&[]));
        assert_eq!((picked.position, picked.hitbox, queries), (PLAIN.from, 0, 0));
    }

    #[test]
    fn a_wanted_hitbox_past_the_last_is_the_last() {
        let three = cubes(&[1.0, 2.0, 3.0]);
        assert_eq!(run(Pick { hitbox: 1, ..PLAIN }, &three).0.hitbox, 1);
        assert_eq!(run(Pick { hitbox: 9, ..PLAIN }, &three).0.hitbox, 2);
        // Only the large one has a volume to speak of, and the wish is lost.
        assert_eq!(run(Pick { hitbox: 0, by_volume: true, ..PLAIN }, &cubes(&[0.0, 0.0, 5.0])).0.hitbox, 2);
    }

    #[test]
    fn a_shell_of_nothing_is_the_surface() {
        for hitbox in 0..3 {
            let (picked, queries) = run(Pick { hitbox, scale: [0.5; 3], shell: 0.0, ..PLAIN }, &cubes(&[4.0; 3]));
            // Half the size, so from a quarter to three quarters.
            assert!(picked.relative.iter().any(|r| *r == 0.25 || *r == 0.75), "{picked:?}");
            assert_eq!(queries, 7);
        }
    }

    // 4F560
    #[test]
    fn a_shell_is_a_part_of_half_the_box() {
        let (one, mut random) = (cubes(&[4.0]), Random::new(Arc::new(Tables::substitute()), 1));
        let pick = Pick { shell: 0.25, ..PLAIN };
        let mut deepest = 0.0_f32;
        for _ in 0..200 {
            let relative = pick.pick(&one, &mut random, &mut 0).relative;
            deepest = deepest.max(relative.map(|r| r.min(1.0 - r)).into_iter().fold(1.0, f32::min));
        }
        assert!((0.08..=0.125).contains(&deepest), "{deepest}");
    }

    #[test]
    fn a_bias_asks_for_more_tries() {
        let one = cubes(&[10.0]);
        assert_eq!(run(PLAIN, &one).1, 4);
        assert_eq!(run(Pick { tries: Tries(1), ..PLAIN }, &one).1, 8);
        assert_eq!(run(Pick { tries: Tries(2), ..PLAIN }, &one).1, 15);
        let (picked, queries) = run(Pick { bias: [0.0, 0.0, 1.0e6], from: [0.0; 3], ..PLAIN }, &one);
        assert_eq!(queries, 30);
        // No other try can have been higher.
        let random = Random::new(Arc::new(Tables::substitute()), 1);
        let highest = (0..6).map(|k| random.drawn(k * 5 + 1 + 1 + 2)).fold(0.0, f32::max);
        assert_eq!(picked.relative[2], highest);
    }
}
