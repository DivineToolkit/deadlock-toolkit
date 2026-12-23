//! Control points: the places an effect is given from outside.

use crate::math::{self, Quat, Vec3, IDENTITY};
use crate::step::Time;

/// How many control points an effect can have.
pub const POINTS: usize = 64;

/// A position and three perpendicular unit axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlPoint {
    pub position: Vec3,
    pub forward: Vec3,
    pub left: Vec3,
    pub up: Vec3,
}

impl Default for ControlPoint {
    fn default() -> Self {
        ControlPoint::at([0.0; 3])
    }
}

impl ControlPoint {
    /// Unturned, at a position.
    pub fn at(position: Vec3) -> ControlPoint {
        ControlPoint { position, forward: [1.0, 0.0, 0.0], left: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0] }
    }

    /// At its place, with the axes of a rotation.
    pub fn turned(self, rotation: Quat) -> ControlPoint {
        let [forward, left, up] = math::to_axes(rotation);
        ControlPoint { forward, left, up, ..self }
    }

    /// The rotation of its axes and the length of the longest (`367F20`).
    pub fn rotation(&self) -> (Quat, f32) {
        math::from_scaled_axes(self.forward, self.left, self.up)
    }

    pub(crate) fn transform(&self) -> Transform {
        let (rotation, scale) = self.rotation();
        Transform { position: self.position, rotation, scale }
    }
}

/// A position, a rotation and a size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Quat,
    /// The length of the longest axis; few classes heed it.
    pub scale: f32,
}

impl Transform {
    pub const IDENTITY: Transform = Transform { position: [0.0; 3], rotation: IDENTITY, scale: 1.0 };

    /// Where a position relative to the transform is.
    pub fn place(&self, v: Vec3) -> Vec3 {
        math::add(math::scale(math::rotate(self.rotation, v), self.scale), self.position)
    }
}

/// All control points of an effect, now and at the frame before.
#[derive(Debug, Clone)]
pub struct ControlPoints {
    current: Vec<ControlPoint>,
    previous: Vec<ControlPoint>,
    changed: Vec<f32>,
    given: Vec<Given>,
    /// Bit by point.
    values: u64,
}

/// What a point was ever given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Given {
    /// Flag 1.
    position: bool,
    /// Flag 2: a position, before the last frame ended.
    earlier: bool,
    /// Flags 4 to 16.
    axes: bool,
}

impl Default for ControlPoints {
    fn default() -> Self {
        ControlPoints {
            current: vec![ControlPoint::default(); POINTS],
            previous: vec![ControlPoint::default(); POINTS],
            changed: vec![-1.0; POINTS],
            given: vec![Given::default(); POINTS],
            values: 0,
        }
    }
}

impl ControlPoints {
    /// What stands in for the points while they are lent.
    pub(crate) fn none() -> ControlPoints {
        ControlPoints { current: Vec::new(), previous: Vec::new(), changed: Vec::new(), given: Vec::new(), values: 0 }
    }

    pub fn get(&self, index: usize) -> ControlPoint {
        self.current.get(index).copied().unwrap_or_default()
    }

    /// The value at the end of the frame before.
    pub fn previous(&self, index: usize) -> ControlPoint {
        self.previous.get(index).copied().unwrap_or_default()
    }

    /// When the point last moved or turned; -1 when it never did.
    pub fn changed(&self, index: usize) -> f32 {
        self.changed.get(index).copied().unwrap_or(-1.0)
    }

    /// Whether the point was ever given a position or axes; some classes leave the others alone.
    pub fn is_given(&self, index: usize) -> bool {
        self.given.get(index).is_some_and(|g| g.position || g.axes)
    }

    /// Whether a function of the system or of one below it reads numbers from the point, not a place.
    pub fn is_value(&self, index: usize) -> bool {
        index < POINTS && self.values >> index & 1 != 0
    }

    pub(crate) fn with_values(self, values: u64) -> ControlPoints {
        ControlPoints { values, ..self }
    }

    /// How far the point moved since the frame before ended, whatever part of the frame a step is.
    pub fn moved(&self, index: usize) -> Vec3 {
        math::sub(self.get(index).position, self.previous(index).position)
    }

    /// Whether the point already had a position when the last frame ended.
    pub fn was_placed(&self, index: usize) -> bool {
        self.given.get(index).is_some_and(|g| g.earlier)
    }

    pub(crate) fn set(&mut self, index: usize, point: ControlPoint, now: f32) -> bool {
        self.change(index, now, |p, given| {
            *p = point;
            (given.position, given.axes) = (true, true);
        })
    }

    // `360E0`
    pub(crate) fn place(&mut self, index: usize, position: Vec3, now: f32) -> bool {
        self.change(index, now, |p, given| (p.position, given.position) = (position, true))
    }

    // `3E9D0`
    pub(crate) fn turn(&mut self, index: usize, rotation: Quat, now: f32) -> bool {
        self.change(index, now, |p, given| (*p, given.axes) = (p.turned(rotation), true))
    }

    // `3E9D0`
    pub(crate) fn orient(&mut self, index: usize, [forward, left, up]: [Vec3; 3], now: f32) -> bool {
        self.change(index, now, |p, given| {
            (p.forward, p.left, p.up) = (forward, left, up);
            given.axes = true;
        })
    }

    fn change(&mut self, index: usize, now: f32, change: impl FnOnce(&mut ControlPoint, &mut Given)) -> bool {
        let (Some(p), Some(changed), Some(given)) = (self.current.get_mut(index), self.changed.get_mut(index), self.given.get_mut(index)) else {
            return false;
        };
        let before = *p;
        change(p, given);
        if *p != before {
            *changed = now;
        }
        true
    }

    /// What a restart does: nothing moved yet (`3FCF0`).
    pub(crate) fn restart(&mut self) {
        self.previous.clone_from(&self.current);
        self.changed.fill(-1.0);
    }

    // `43DA0`
    pub(crate) fn end_frame(&mut self) {
        self.previous.clone_from(&self.current);
        self.given.iter_mut().for_each(|g| g.earlier |= g.position);
    }

    /// Where the point was at `at`, between the frame before and now (`BBA20`).
    pub fn transform_at(&self, index: usize, time: &Time, at: f32) -> Transform {
        let now = self.get(index).transform();
        if time.current == at || time.dt == 0.0 {
            return now;
        }
        let before = self.previous(index).transform();
        let t = math::saturate((time.dt - (time.current - at)) / time.dt);
        Transform {
            position: math::add(math::scale(math::sub(now.position, before.position), t), before.position),
            rotation: math::blend(before.rotation, now.rotation, t),
            scale: (now.scale - before.scale) * t + before.scale,
        }
    }

    /// The point a particle born at `born` is placed by: between the last frame and this one, with the last frame's
    /// axes only for a birth at its very end (`C23E0`).
    pub fn born_at_frame(&self, index: usize, time: &Time, born: f32) -> ControlPoint {
        let (now, before) = (self.get(index), self.previous(index));
        if time.dt == 0.0 {
            return now;
        }
        let t = ((time.dt - (time.current - born)) / time.dt).max(0.0);
        let position = std::array::from_fn(|k| (now.position[k] - before.position[k]) * t + before.position[k]);
        let axes = if born == time.current - time.dt { before } else { now };
        ControlPoint { position, ..axes }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_two_frames() {
        let mut p = ControlPoints::default();
        assert!(p.set(3, ControlPoint::at([10.0, 0.0, -4.0]), 0.5));
        assert!(!p.set(64, ControlPoint::default(), 0.5));
        let time = Time { current: 2.0, previous: 1.5, dt: 0.5, ..Time::default() };
        assert_eq!(p.transform_at(3, &time, 2.0).position, [10.0, 0.0, -4.0]);
        assert_eq!(p.transform_at(3, &time, 1.75).position, [5.0, 0.0, -2.0]);
        assert_eq!(p.transform_at(3, &time, 0.0).position, [0.0; 3]);
        assert_eq!(p.transform_at(3, &time, 1.75).rotation, IDENTITY);
        assert!(p.set(3, ControlPoint::at([10.0, 0.0, -4.0]), 0.75));
        assert_eq!([p.changed(3), p.changed(4)], [0.5, -1.0]);
        p.end_frame();
        assert_eq!(p.transform_at(3, &time, 1.5).position, [10.0, 0.0, -4.0]);
    }

    // 367F20, BBA20
    #[test]
    fn a_point_with_long_axes_has_a_scale() {
        let mut p = ControlPoints::default();
        let long = ControlPoint { forward: [3.0, 0.0, 0.0], ..ControlPoint::default() };
        p.set(0, long, 0.0);
        let time = Time { current: 1.0, dt: 1.0, ..Time::default() };
        assert_eq!([1.0, 0.5, 0.0].map(|at| p.transform_at(0, &time, at).scale), [3.0, 2.0, 1.0]);
        assert_eq!(p.transform_at(0, &time, 1.0).place([1.0, 0.0, 2.0]), [3.0, 0.0, 6.0]);
    }

    // 360E0, 3E9D0, 43DA0
    #[test]
    fn points_know_what_they_were_given() {
        let mut p = ControlPoints::default();
        let of = |p: &ControlPoints, i| (p.is_given(i), p.was_placed(i));
        assert_eq!(of(&p, 0), (false, false));
        // Even the values it has already.
        p.place(0, [0.0; 3], 0.0);
        p.turn(1, IDENTITY, 0.0);
        assert_eq!([of(&p, 0), of(&p, 1), of(&p, 2)], [(true, false), (true, false), (false, false)]);
        p.end_frame();
        assert_eq!([of(&p, 0), of(&p, 1), of(&p, 64)], [(true, true), (true, false), (false, false)]);
    }
}
