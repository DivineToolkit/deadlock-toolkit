// Keeps particles between two distances of their place on a line through timed control points.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_ConstrainDistanceToUserSpecifiedPath", list: List::Constraints, engine: &[0xEBE80, 0xA3630], notes: &[], build };

/// How many places the line can have, the closing one of a loop included.
const PLACES: usize = 32;

struct Stop {
    control_point: i32,
    local: bool,
    offset: Vec3,
    duration: f32,
}

struct UserPath {
    min: f32,
    max: f32,
    time_scale: f32,
    looped: bool,
    stops: Vec<Stop>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let min = b.float("m_fMinDistance")?;
    let max = b.float("m_flMaxDistance")?;
    let time_scale = b.float("m_flTimeScale")?;
    let looped = b.bool("m_bLoopedPath")?;
    let stops = b.objects("m_pointList", |o| {
        Ok(Stop {
            control_point: o.int_or("m_nControlPoint", 0)?.clamp(0, 63),
            local: o.bool_or("m_bLocalCoords", false)?,
            offset: o.vector_or("m_vOffset", [0.0; 3])?,
            duration: o.float("m_flTimeDuration")?,
        })
    })?;
    Ok(Built::constraint(UserPath { min, max, time_scale, looped, stops }))
}

/// A place of the line and the time it is reached.
type Knot = (f32, Vec3);

/// Where the line is at `t`, when a part of it has that time.
fn on_line(knots: &[Knot], t: f32) -> Option<Vec3> {
    let mut found = None;
    for pair in knots.windows(2) {
        let &[(from, a), (to, b)] = pair else { continue };
        if from <= t && t <= to {
            let part = (t - from) / (to - from);
            found = Some(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * part));
        }
    }
    found
}

impl UserPath {
    fn knots(&self, cx: &StepCx) -> (Vec<Knot>, f32) {
        let mut total = 0.0;
        let mut knots: Vec<Knot> = self
            .stops
            .iter()
            .take(PLACES)
            .map(|s| {
                let point = cx.points.get(s.control_point as usize);
                let o = s.offset;
                let offset = if s.local { std::array::from_fn(|k| (o[1] * point.left[k] + o[0] * point.forward[k]) + o[2] * point.up[k]) } else { o };
                let knot = (total, math::add(point.position, offset));
                total += s.duration;
                knot
            })
            .collect();
        if self.looped && knots.len() < PLACES {
            if let Some(&(_, first)) = knots.first() {
                knots.push((total, first));
            }
        }
        (knots, total)
    }

    /// A particle put back, when it is out of the shell around its place.
    fn held(&self, at: Vec3, target: Vec3, reciprocal: Reciprocal) -> Option<Vec3> {
        let [x, y, z] = math::sub(at, target);
        let length = ((z * z + y * y) + x * x).sqrt();
        let most = if self.min > self.max { self.min } else { self.max };
        if !(length < self.min || most < length) {
            return None;
        }
        let near = if length < most { length } else { most };
        let distance = if near > self.min { near } else { self.min };
        let per = reciprocal.root(z * z + (y * y + x * x));
        Some(std::array::from_fn(|k| target[k] + (per * [x, y, z][k]) * distance))
    }
}

impl Constraint for UserPath {
    type State = ();

    fn access(&self) -> Access {
        let position = Attribute::POSITION.set();
        Access { reads: position | Attribute::CREATION_TIME.set(), writes: position, ..Access::default() }
    }

    fn enforce(&self, _: &mut (), cx: &mut StepCx) -> bool {
        if self.stops.len() < 2 {
            return false;
        }
        let (knots, total) = self.knots(cx);
        let mut moved = false;
        for first in (0..cx.particles.lanes()).step_by(4) {
            let lanes: [usize; 4] = std::array::from_fn(|k| first + k);
            let before = lanes.map(|i| cx.particles.vector(Attribute::POSITION, i));
            let targets: [Option<Vec3>; 4] = lanes.map(|i| {
                let mut t = (cx.time.current - cx.particles.float(Attribute::CREATION_TIME, i)) * self.time_scale;
                if self.looped {
                    t %= total;
                }
                on_line(&knots, t)
            });
            for ((i, at), target) in lanes.into_iter().zip(before).zip(targets) {
                let Some(target) = target else { continue };
                if let Some(p) = self.held(at, target, cx.reciprocal) {
                    moved = true;
                    cx.particles.set_vector(Attribute::POSITION, i, p);
                }
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KNOTS: [Knot; 3] = [(0.0, [0.0; 3]), (1.0, [10.0, 0.0, 0.0]), (3.0, [10.0, 20.0, 0.0])];

    fn shell(min: f32, max: f32) -> UserPath {
        UserPath { min, max, time_scale: 1.0, looped: false, stops: Vec::new() }
    }

    // EC1E0 to EC260
    #[test]
    fn a_time_lies_on_the_part_that_holds_it() {
        assert_eq!(on_line(&KNOTS, 0.5), Some([5.0, 0.0, 0.0]));
        assert_eq!(on_line(&KNOTS, 2.0), Some([10.0, 10.0, 0.0]));
        assert_eq!(on_line(&KNOTS, 3.5), None);
        assert_eq!(on_line(&KNOTS[..1], 0.0), None);
    }

    // EC2C0 to EC350
    #[test]
    fn only_what_is_out_of_the_shell_moves() {
        let held = |at, min, max| shell(min, max).held(at, [0.0; 3], Reciprocal::Exact);
        assert_eq!(held([0.0, 8.0, 0.0], 1.0, 2.0), Some([0.0, 2.0, 0.0]));
        assert_eq!(held([0.5, 0.0, 0.0], 1.0, 2.0), Some([1.0, 0.0, 0.0]));
        assert_eq!(held([1.5, 0.0, 0.0], 1.0, 2.0), None);
        // A greatest distance below the least one counts as the least.
        assert_eq!(held([4.0, 0.0, 0.0], 2.0, 1.0), Some([2.0, 0.0, 0.0]));
    }

    #[test]
    fn a_particle_in_the_middle_has_no_direction_to_go() {
        let p = shell(1.0, 2.0).held([0.0; 3], [0.0; 3], Reciprocal::Exact);
        assert!(p.is_some_and(|p| p.iter().all(|c| c.is_nan())));
    }
}
