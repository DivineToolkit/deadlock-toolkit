use s2_particle::typed::TransformInput;

use crate::math::{self, Vec3, IDENTITY};
use crate::point::{ControlPoints, Transform};
use crate::step::Time;

/// A transform input, ready to evaluate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransformValue {
    /// Not set.
    Identity,
    Point {
        index: usize,
        use_orientation: bool,
    },
}

impl TransformValue {
    pub(crate) fn new(input: &TransformInput) -> Result<TransformValue, String> {
        match input.kind.value {
            0 => Ok(TransformValue::Identity),
            2 => Ok(TransformValue::Point { index: input.control_point.clamp(0, 63) as usize, use_orientation: input.use_orientation }),
            v => Err(input.kind.name.map_or_else(|| format!("transform type {v}"), str::to_owned)),
        }
    }

    /// The transform at a time inside the step.
    pub fn at(&self, points: &ControlPoints, time: &Time, at: f32) -> Transform {
        self.resolve(|index| points.transform_at(index, time, at))
    }

    /// Where a position relative to the transform is now, sized by the point's axes too (`282FF0`).
    pub fn place(&self, points: &ControlPoints, v: Vec3) -> Vec3 {
        let TransformValue::Point { index, use_orientation } = *self else { return v };
        let point = points.get(index);
        let (rotation, size) = point.rotation();
        let rotation = if use_orientation { rotation } else { IDENTITY };
        math::add(math::scale(math::rotate(rotation, v), size), point.position)
    }

    /// The transform at the end of the frame before.
    pub fn previous(&self, points: &ControlPoints) -> Transform {
        self.resolve(|index| points.previous(index).transform())
    }

    fn resolve(&self, get: impl Fn(usize) -> Transform) -> Transform {
        match self {
            TransformValue::Identity => Transform::IDENTITY,
            TransformValue::Point { index, use_orientation: true } => get(*index),
            TransformValue::Point { index, use_orientation: false } => Transform { rotation: IDENTITY, ..get(*index) },
        }
    }
}
