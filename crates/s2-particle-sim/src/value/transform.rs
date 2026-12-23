use s2_particle::typed::TransformInput;

use super::scope::{Scope, Setup};
use crate::math::{finite, truncate, Vec3, IDENTITY};
use crate::point::{ControlPoints, Transform, POINTS};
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
            // A name nobody can set (`38B240`).
            1 if input.name.is_empty() => Ok(TransformValue::Identity),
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
        self.resolve(|index| points.get(index).transform()).place(v)
    }

    /// The control point behind the transform.
    pub fn point(&self) -> Option<usize> {
        match *self {
            TransformValue::Identity => None,
            TransformValue::Point { index, .. } => Some(index),
        }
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

/// A transform input that may also stand for several control points and picks one every time it is asked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnyTransform {
    kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    One(TransformValue),
    Among { range: PointRange, use_orientation: bool },
}

impl AnyTransform {
    pub(crate) fn new(input: &TransformInput) -> Result<AnyTransform, String> {
        let kind = if input.kind.value == 3 {
            let last = input.range_max.clamp(-1, POINTS as i64 - 1) as i32;
            let range = PointRange { first: Setup::point(input.control_point), last, growth: finite(input.growth_time) };
            Kind::Among { range, use_orientation: input.use_orientation }
        } else {
            Kind::One(TransformValue::new(input)?)
        };
        Ok(AnyTransform { kind })
    }

    /// The transform at a time inside the step.
    pub fn at(&self, cx: &mut impl Scope, at: f32) -> Transform {
        match self.kind {
            Kind::One(t) => t.at(cx.now().points, cx.now().time, at),
            Kind::Among { range, use_orientation } => {
                let point = range.pick(cx);
                let t = cx.now().points.born_at_frame(point, cx.now().time, at).transform();
                Transform { rotation: if use_orientation { t.rotation } else { IDENTITY }, ..t }
            }
        }
    }

    pub fn now(&self, cx: &mut impl Scope) -> Transform {
        let at = cx.now().time.current;
        self.at(cx, at)
    }

    /// The transform at the end of the frame before; of several points another one than for the present (`BB9C0`).
    pub fn previous(&self, cx: &mut impl Scope) -> Transform {
        match self.kind {
            Kind::One(t) => t.previous(cx.now().points),
            Kind::Among { .. } => {
                let start = cx.now().time.current - cx.now().time.dt;
                self.at(cx, start)
            }
        }
    }
}

/// The control points from `first` to `last`; until the growth time is over the later ones come in one by one.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PointRange {
    first: usize,
    last: i32,
    growth: f32,
}

impl PointRange {
    /// Points nobody set are among them, points that hold numbers are not (`BB2D0`).
    fn open(self, points: &ControlPoints) -> Vec<usize> {
        let end = usize::try_from(self.last).map_or(0, |last| last + 1);
        (self.first..end).filter(|i| !points.is_value(*i) && points.get(*i).position != [f32::MAX; 3]).collect()
    }

    // `BB780`
    fn pick(self, cx: &mut impl Scope) -> usize {
        let open = self.open(cx.now().points);
        let grown = if self.growth == 0.0 { 1.0 } else { cx.now().time.current.min(self.growth) / self.growth };
        if grown >= 1.0 && open.is_empty() {
            return self.first;
        }
        let mut below = |n: i32| truncate(n as f32 * cx.random().query());
        let mut wanted = None;
        if grown < 1.0 {
            let first = self.first as i32;
            let last = ((self.last.max(first) - first) as f32 * grown.max(0.0) + first as f32).floor();
            wanted = usize::try_from(first + below(truncate(last) - first + 1)).ok().filter(|p| open.contains(p));
        }
        wanted.or_else(|| open.get(below(open.len() as i32) as usize).copied()).unwrap_or(self.first)
    }
}

#[cfg(test)]
mod tests {
    use super::super::still::Still;
    use super::*;
    use crate::point::ControlPoint;

    fn range(first: usize, last: i32, growth: f32) -> AnyTransform {
        AnyTransform { kind: Kind::Among { range: PointRange { first, last, growth }, use_orientation: false } }
    }

    /// A system where point `i` is at x = `i`, and 2 holds a number.
    fn still(age: f32) -> Still {
        let mut s = Still::new(1);
        s.points = ControlPoints::default().with_values(1 << 2);
        for i in 0..POINTS {
            s.points.set(i, ControlPoint { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], ..ControlPoint::at([i as f32, 0.0, 0.0]) }, 0.0);
        }
        s.time.current = age;
        s
    }

    // BB780, BB2D0
    #[test]
    fn a_range_picks_one_of_its_points_with_a_draw() {
        let mut s = still(1.0);
        s.points.place(5, [f32::MAX; 3], 0.0);
        let want: Vec<f32> = (0..40).map(|k| [1.0, 3.0, 4.0][(s.random.drawn(k) * 3.0) as usize]).collect();
        let got: Vec<Transform> = (0..40).map(|_| range(1, 5, 0.0).now(&mut s)).collect();
        assert_eq!(got.iter().map(|t| t.position[0]).collect::<Vec<_>>(), want);
        assert!(got.iter().all(|t| t.rotation == IDENTITY));
        assert_eq!(s.random.queries(), 40);
        // Nothing to pick from: the first, without a draw.
        assert_eq!([range(2, 2, 0.0), range(9, 0, 0.0)].map(|r| r.now(&mut s).position[0]), [2.0, 9.0]);
        assert_eq!(s.random.queries(), 40);
    }

    #[test]
    fn a_growing_range_starts_with_its_first_points() {
        let mut s = still(1.0);
        let r = range(3, 13, 4.0);
        // A quarter of ten points further, rounded down.
        let got: Vec<f32> = (0..60).map(|_| r.now(&mut s).position[0]).collect();
        assert!([3.0, 4.0, 5.0].iter().all(|x| got.contains(x)) && got.iter().all(|x| *x <= 5.0));
        assert_eq!(s.random.queries(), 60);
        // One that is not there takes another draw, among all.
        let mut s = still(0.0);
        let first = (s.random.drawn(1) * 3.0) as usize;
        assert_eq!((range(2, 5, 4.0).now(&mut s).position[0], s.random.queries()), ([3.0, 4.0, 5.0][first], 2));
    }
}
