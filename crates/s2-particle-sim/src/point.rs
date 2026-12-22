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
        Transform { position: self.position, rotation: math::from_axes(self.forward, self.left, self.up) }
    }
}

/// A position and a rotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Quat,
}

impl Transform {
    pub const IDENTITY: Transform = Transform { position: [0.0; 3], rotation: IDENTITY };
}

/// All control points of an effect, now and at the frame before.
#[derive(Debug, Clone)]
pub struct ControlPoints {
    current: Vec<ControlPoint>,
    previous: Vec<ControlPoint>,
    changed: Vec<f32>,
}

impl Default for ControlPoints {
    fn default() -> Self {
        ControlPoints { current: vec![ControlPoint::default(); POINTS], previous: vec![ControlPoint::default(); POINTS], changed: vec![-1.0; POINTS] }
    }
}

impl ControlPoints {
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

    pub(crate) fn set(&mut self, index: usize, point: ControlPoint, now: f32) -> bool {
        let (Some(p), Some(changed)) = (self.current.get_mut(index), self.changed.get_mut(index)) else { return false };
        if *p != point {
            (*p, *changed) = (point, now);
        }
        true
    }

    pub(crate) fn end_frame(&mut self) {
        self.previous.clone_from(&self.current);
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
        }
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
}
