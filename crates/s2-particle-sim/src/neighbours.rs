//! Pairs of particles close to each other, as the engine's tree of boxes finds them.

use crate::attribute::Attribute;
use crate::math::{truncate, Vec3};
use crate::op::StepCx;
use crate::store::Particles;

/// Boxes looked at together, and again that many of those.
const GROUP: usize = 32;

/// Three bytes for each corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bytes {
    min: [i8; 3],
    max: [i8; 3],
}

impl Bytes {
    const NOTHING: Bytes = Bytes { min: [i8::MAX; 3], max: [i8::MIN; 3] };

    fn meets(&self, other: &Bytes) -> bool {
        (0..3).all(|k| self.min[k] <= other.max[k] && other.min[k] <= self.max[k])
    }

    fn and(self, other: &Bytes) -> Bytes {
        Bytes { min: std::array::from_fn(|k| self.min[k].min(other.min[k])), max: std::array::from_fn(|k| self.max[k].max(other.max[k])) }
    }

    /// The middle on a curve that keeps near places together (`56090`, `56A90`).
    fn key(&self) -> u32 {
        let [x, y, z] = std::array::from_fn(|k| {
            let middle = (i32::from(self.min[k]) + i32::from(self.max[k])) >> 1;
            // Each byte of the widened number on its own, so the two bits above the first say the sign.
            spread(u32::from_le_bytes(middle.to_le_bytes().map(|b| b.wrapping_add(0x7F))) & 0x3FF)
        });
        x + (y << 1) + (z << 2)
    }
}

/// Moves the ten bits apart, two places between each.
fn spread(v: u32) -> u32 {
    let v = (v ^ (v << 16)) & 0xFF00_00FF;
    let v = (v ^ (v << 8)) & 0x0300_F00F;
    let v = (v ^ (v << 4)) & 0x030C_30C3;
    (v ^ (v << 2)) & 0x0924_9249
}

/// The box of the system in 255 steps an axis.
struct Grid {
    centre: Vec3,
    scale: Vec3,
}

impl Grid {
    // `53490`
    fn new([min, max]: [Vec3; 2], radius: f32) -> Grid {
        let min = min.map(|c| (c - radius) - 1.0);
        let max = max.map(|c| (c + radius) + 1.0);
        Grid { centre: std::array::from_fn(|k| (max[k] - min[k]) * 0.501_960_8 + min[k]), scale: std::array::from_fn(|k| 255.0 / (max[k] - min[k])) }
    }

    // `4B9F0`: the low byte alone is kept, so a particle far outside comes back in on the other side.
    fn of(&self, at: Vec3, radius: f32) -> Bytes {
        let byte = |v: f32| truncate(v).to_le_bytes()[0].cast_signed();
        Bytes {
            min: std::array::from_fn(|k| byte((((at[k] - radius) - self.centre[k]) * self.scale[k]).floor())),
            max: std::array::from_fn(|k| byte((((radius + at[k]) - self.centre[k]) * self.scale[k]).ceil())),
        }
    }
}

/// The particles in the order of the tree, with their boxes.
struct Tree {
    order: Vec<usize>,
    boxes: Vec<Bytes>,
}

impl Tree {
    // `53690`
    fn new(particles: &Particles, around: [Vec3; 2], radius: f32) -> Tree {
        let grid = Grid::new(around, radius);
        let of = |i| grid.of(particles.vector(Attribute::POSITION, i), radius + particles.float(Attribute::RADIUS, i));
        let mut all: Vec<(u32, usize, Bytes)> = (0..particles.len()).map(|i| (i, of(i))).map(|(i, b)| (b.key(), i, b)).collect();
        all.sort_unstable_by_key(|&(key, i, _)| (key, i));
        Tree { order: all.iter().map(|p| p.1).collect(), boxes: all.iter().map(|p| p.2).collect() }
    }

    /// Each pair of boxes that meet, once (`121C00`, `1227D0`).
    fn pairs(&self, mut each: impl FnMut(usize, usize)) {
        let groups: Vec<Bytes> = self.boxes.chunks(GROUP).map(|g| g.iter().fold(Bytes::NOTHING, Bytes::and)).collect();
        let tops = groups.len().div_ceil(GROUP);
        let below = |top: usize| top * GROUP..((top + 1) * GROUP).min(groups.len());
        for (i, j) in (0..tops).flat_map(|i| (i..tops).map(move |j| (i, j))) {
            for a in below(i) {
                for b in below(j).filter(|&b| b >= a && groups[a].meets(&groups[b])) {
                    self.pairs_of([a, b], &mut each);
                }
            }
        }
    }

    fn pairs_of(&self, groups: [usize; 2], each: &mut impl FnMut(usize, usize)) {
        let [a, b] = groups.map(|g| g * GROUP..((g + 1) * GROUP).min(self.boxes.len()));
        for i in a {
            for j in b.clone().filter(|&j| j > i && self.boxes[i].meets(&self.boxes[j])) {
                each(self.order[i], self.order[j]);
            }
        }
    }
}

impl StepCx {
    /// Calls `each` once for every two particles about `radius` apart and their own radii, in the engine's order. Boxes in
    /// 255 steps of the system's [box](Self::bounds) decide, so some further apart come too. The function must
    /// [ask](crate::op::Access::bounds) for that box; without one there are no pairs.
    ///
    /// Above 1024 particles the engine shares the work among threads, and its order is not the same each time.
    #[doc(hidden)]
    pub fn each_near(&self, radius: f32, each: impl FnMut(usize, usize)) {
        if self.has_bounds() {
            Tree::new(&self.particles, self.bounds(), radius).pairs(each);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Cell, Masks};

    fn at(x: i8) -> Bytes {
        Bytes { min: [x; 3], max: [x + 1; 3] }
    }

    fn pairs(boxes: Vec<Bytes>) -> Vec<(usize, usize)> {
        let mut all = vec![];
        Tree { order: (0..boxes.len()).collect(), boxes }.pairs(|a, b| all.push((a, b)));
        all
    }

    #[test]
    fn the_axes_take_turns_in_the_key() {
        assert_eq!(spread(0x3FF), 0x0924_9249);
        assert_eq!(spread(0b101), 0b100_0001);
        let of = |min: [i8; 3]| Bytes { min, max: min }.key();
        assert!(of([1, 0, 0]) < of([0, 1, 0]) && of([0, 1, 0]) < of([0, 0, 1]));
        // The lowest byte turns over, and the sign bits still put it below 0.
        assert!(of([-127, 0, 0]) < of([-1, 0, 0]) && of([-1, 0, 0]) < of([-128, 0, 0]) && of([-128, 0, 0]) < of([0; 3]));
    }

    #[test]
    fn a_box_is_rounded_outwards() {
        // 253 across and one more on each side: a step is 1, and the middle is 127.
        let grid = Grid::new([[0.0; 3], [253.0; 3]], 0.0);
        assert_eq!(grid.scale, [1.0; 3]);
        assert_eq!(grid.of([127.5; 3], 0.0), Bytes { min: [0; 3], max: [1; 3] });
        assert_eq!(grid.of([127.5; 3], 2.0), Bytes { min: [-2; 3], max: [3; 3] });
    }

    #[test]
    fn the_tree_goes_by_place_and_then_by_particle() {
        let live = Attribute::POSITION.set() | Attribute::RADIUS.set();
        let mut particles = Particles::new(8, Masks { live, written: live, ..Masks::default() }, |_| Cell::Float(0.0));
        for i in particles.create(5) {
            particles.set_vector(Attribute::POSITION, i, [[90.0; 3], [50.0; 3], [10.0; 3], [50.0; 3], [0.0; 3]][i]);
        }
        assert_eq!(Tree::new(&particles, [[0.0; 3], [100.0; 3]], 1.0).order, [4, 2, 1, 3, 0]);
    }

    #[test]
    fn pairs_come_once_and_group_by_group() {
        assert_eq!(pairs(vec![at(0), at(10), at(1), at(11)]), [(0, 2), (1, 3)]);
        let all = pairs(vec![at(0); 40]);
        assert_eq!(all.len(), 40 * 39 / 2);
        // The first group with itself, then with the second.
        assert_eq!((all[495], all[496], all[504]), ((30, 31), (0, 32), (1, 32)));
        let many = pairs(vec![at(0); 1100]);
        assert_eq!(many.len(), 1100 * 1099 / 2);
    }
}
