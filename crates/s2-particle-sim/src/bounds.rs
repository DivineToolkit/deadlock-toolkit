//! The box round what a system shows, which some functions ask for.

use crate::attribute::Attribute;
use crate::math::{add, scale, sub, unit, Vec3};
use crate::step::Sim;

/// How far a renderer draws behind each particle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reach {
    pub max: f32,
    /// Whether the way since the last step counts as a speed.
    pub per_second: bool,
}

/// The box with nothing in it; the engine starts from it and its middle is 0.
pub(crate) const NOTHING: [Vec3; 2] = [[f32::MAX; 3], [f32::MIN; 3]];

fn round([a, b]: [Vec3; 2], [c, d]: [Vec3; 2]) -> [Vec3; 2] {
    [std::array::from_fn(|k| a[k].min(c[k])), std::array::from_fn(|k| b[k].max(d[k]))]
}

impl Sim {
    /// The box round the particles and round those of the systems below; `None` when there is nothing or the system has no
    /// box (`4A1E0`). The models a renderer draws are left out.
    pub(crate) fn measure(&self) -> Option<[Vec3; 2]> {
        let margin = self.program().definition().margin?;
        let own = self.measure_own().map(|[a, b]| [add(a, margin[0]), add(b, margin[1])]);
        self.children().filter_map(Sim::measure).chain(own).reduce(round)
    }

    // `4A850`
    fn measure_own(&self) -> Option<[Vec3; 2]> {
        let (p, time) = (&self.cx.particles, &self.cx.time);
        let whole = p.len() & !3;
        let reach = self.program().reach.filter(|r| r.max > 0.0);
        let per = |r: &Reach| if r.per_second && time.dt != 0.0 { 1.0 / time.dt } else { 1.0 };
        let around = |at: Vec3, radius: f32| [at.map(|c| c - radius), at.map(|c| c + radius)];
        let boxes = (0..p.len()).map(|i| {
            let (at, radius) = (p.vector(Attribute::POSITION, i), p.float(Attribute::RADIUS, i));
            let Some(r) = &reach else { return around(at, radius) };
            let way = sub(p.vector(Attribute::PREVIOUS_POSITION, i), at);
            let length = ((way[1] * way[1] + way[0] * way[0]) + way[2] * way[2]).sqrt().max(0.001);
            let along = if i < whole { scale(way, self.cx.reciprocal.refined(length)) } else { unit(way) };
            let end = add(at, scale(along, ((length * p.float(Attribute::TRAIL_LENGTH, i)) * per(r)).min(r.max)));
            round(around(at, radius), around(end, radius))
        });
        boxes.reduce(round)
    }
}
