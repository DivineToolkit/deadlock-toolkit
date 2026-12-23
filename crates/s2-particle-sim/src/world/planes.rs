//! Flat pieces of the world found once around a point, to be met again and again without a line for each particle.

use crate::math::{self, Vec3};
use crate::op::StepCx;
use crate::world::Ray;

/// A flat piece of the world that a line met.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    pub point: Vec3,
    pub normal: Vec3,
    /// Whether it belongs to the map and not to an object in it.
    pub is_world: bool,
}

/// Where the lines go that look for planes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// One line down, a single time.
    Down,
    /// To all sides: 26 lines, and later one of them at a time.
    Around,
}

/// When to look for planes again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Again {
    /// After as many seconds, when not below 0.
    pub every: f32,
    /// When the point has moved as far.
    pub moved: f32,
}

/// The planes around a point. A line that met nothing leaves a place without one.
#[derive(Debug, Clone, Default)]
pub struct Planes {
    found: Vec<Option<Plane>>,
    /// The place the next one takes once all are taken.
    next: usize,
    /// Which side the next single line goes to.
    side: i32,
    looked: Option<f32>,
    from: Vec3,
}

/// How many lines go to all sides; the places after them are for planes met later.
const SIDES: usize = 26;
const PLACES: usize = 41;
const REACH: f32 = 1000.0;

impl Planes {
    /// Looks around `from` when it is time to, with the mask, group and set of `ray` (`ED7E0`).
    pub fn refresh(&mut self, cx: &StepCx, look: Look, from: Vec3, again: Again, ray: &Ray) {
        if look == Look::Down && !self.found.is_empty() {
            return;
        }
        let now = cx.time.current;
        let due = self.looked.is_none_or(|t| again.every >= 0.0 && now > again.every + t);
        let [x, y, z] = math::sub(from, self.from);
        if !due && again.moved * again.moved > (y * y + x * x) + z * z {
            return;
        }
        (self.looked, self.from) = (Some(now), from);
        // `ED500`
        let plane = |way: Vec3| {
            let hit = cx.trace(&Ray { start: from, end: math::add(way, from), ..*ray });
            let point = math::add(math::scale(way, hit.fraction), from);
            (hit.fraction < 1.0).then_some(Plane { point, normal: hit.normal, is_world: hit.is_world })
        };
        if look == Look::Down {
            self.found = vec![plane([0.0, 0.0, -REACH])];
            self.next = 1;
        } else if due && self.next >= SIDES {
            let side = if self.side > SIDES as i32 { 0 } else { self.side };
            // One of the 27 goes nowhere, and they are not in the order of the first look.
            let new = plane([side, side / 3, side / 9].map(|n| (n % 3 - 1) as f32 * REACH));
            if let Some(old) = self.found.get_mut(side as usize) {
                *old = new;
            }
            self.side = side + 1;
        } else {
            self.found.clear();
            for n in (0..27).filter(|n| *n != 13) {
                self.found.push(plane([n / 9, n / 3 % 3, n % 3].map(|n| (n - 1) as f32 * REACH)));
            }
            self.next = SIDES;
        }
    }

    /// Keeps a plane met since, until the next look to all sides (`1000EB`).
    pub fn add(&mut self, plane: Plane) {
        let mut place = self.next;
        self.next += 1;
        if self.found.len() < PLACES {
            place = self.found.len();
            self.found.push(None);
        } else if self.next >= PLACES {
            (place, self.next) = (SIDES, SIDES);
        }
        if let Some(old) = self.found.get_mut(place) {
            *old = Some(plane);
        }
    }

    /// The first plane a line crosses from its front to its back, and how far along (`EE940`).
    pub fn first(&self, start: Vec3, end: Vec3) -> Option<(f32, Plane)> {
        let mut first: Option<(f32, Plane)> = None;
        for plane in self.found.iter().flatten() {
            let before = |p: Vec3| {
                let [x, y, z] = math::mul(math::sub(p, plane.point), plane.normal);
                (y + z) + x
            };
            let (from, to) = (before(start), before(end));
            let along = from / (from - to);
            if from >= 0.0 && to < 0.0 && first.is_none_or(|(least, _)| along < least) {
                first = Some((along, *plane));
            }
        }
        first
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor(z: f32) -> Plane {
        Plane { point: [0.0, 0.0, z], normal: [0.0, 0.0, 1.0], is_world: true }
    }

    #[test]
    fn a_line_meets_the_first_plane_it_goes_behind() {
        let mut planes = Planes::default();
        assert_eq!(planes.first([0.0, 0.0, 8.0], [0.0, 0.0, -8.0]), None);
        [0.0, 4.0, -2.0].into_iter().for_each(|z| planes.add(floor(z)));
        assert_eq!(planes.first([0.0, 0.0, 8.0], [0.0, 0.0, -8.0]), Some((0.25, floor(4.0))));
        assert_eq!(planes.first([0.0, 0.0, 2.0], [0.0, 0.0, -6.0]), Some((0.25, floor(0.0))));
        // From behind it goes through; from the plane itself it does not.
        assert_eq!(planes.first([0.0, 0.0, -8.0], [0.0, 0.0, 8.0]), None);
        assert_eq!(planes.first([0.0, 0.0, 0.0], [0.0, 0.0, -1.0]), Some((0.0, floor(0.0))));
    }

    #[test]
    fn planes_met_later_take_the_places_after_the_sides_in_turn() {
        let mut planes = Planes { found: vec![None; SIDES], next: SIDES, ..Planes::default() };
        (0..PLACES - SIDES).for_each(|k| planes.add(floor(k as f32)));
        assert_eq!((planes.found.len(), planes.found[SIDES], planes.found[PLACES - 1]), (PLACES, Some(floor(0.0)), Some(floor(14.0))));
        // The first place is taken twice in a row.
        (100..103).for_each(|k| planes.add(floor(k as f32)));
        assert_eq!(planes.found[SIDES..SIDES + 3], [Some(floor(101.0)), Some(floor(102.0)), Some(floor(2.0))]);
    }
}
