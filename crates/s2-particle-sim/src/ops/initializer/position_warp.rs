// Scales new particles' places in a control point's space, between two sizes: by chance, over time or by count.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_PositionWarp", list: List::Initializers, engine: &[0x147470, 0x147410, 0x147420, 0xC23E0], notes: &[], build };

struct Warp {
    /// The two sizes, the one a value of 0 gives first.
    ends: [VectorValue; 2],
    /// A control point whose position multiplies both sizes.
    size_point: Option<usize>,
    point: usize,
    /// The part of the size that multiplies the radius.
    radius: Option<usize>,
    time: f32,
    start: f32,
    previous_scale: f32,
    count: bool,
}

/// When the function began and how many particles it has placed.
#[derive(Clone, Default)]
struct Progress {
    since: f32,
    placed: i32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let [min, max] = [b.vector_input("m_vecWarpMin")?, b.vector_input("m_vecWarpMax")?];
    let size_point = b.int("m_nScaleControlPointNumber")?;
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    let radius = b.int("m_nRadiusComponent")?.clamp(-1, 2);
    let time = b.float("m_flWarpTime")?;
    let start = b.float("m_flWarpStartTime")?;
    let previous_scale = b.float("m_flPrevPosScale")?;
    let invert = b.bool("m_bInvertWarp")?;
    let count = b.bool("m_bUseCount")?;
    Ok(Built::initializer(Warp {
        ends: if invert { [max, min] } else { [min, max] },
        size_point: (size_point >= 0).then(|| size_point.min(63) as usize),
        point,
        radius: usize::try_from(radius).ok(),
        time,
        start,
        previous_scale,
        count,
    }))
}

/// How far `x` is from `low` to `high`, between 0 and 1.
fn part(x: f32, low: f32, high: f32) -> f32 {
    if low == high {
        return if x - high < 0.0 { 0.0 } else { 1.0 };
    }
    math::saturate((x - low) / (high - low))
}

/// A position counted in a control point's axes.
fn local(frame: ControlPoint, at: Vec3) -> Vec3 {
    let d = math::sub(at, frame.position);
    [frame.forward, frame.left, frame.up].map(|a| (a[1] * d[1] + a[0] * d[0]) + a[2] * d[2])
}

fn world(frame: ControlPoint, [x, y, z]: Vec3) -> Vec3 {
    std::array::from_fn(|k| (frame.forward[k] * x + frame.up[k] * z) + (frame.left[k] * y + frame.position[k]))
}

impl Warp {
    /// The size for one particle born at `born`.
    fn size(&self, progress: &mut Progress, cx: &mut StepCx, born: f32, [from, to]: [Vec3; 2]) -> Vec3 {
        let span = math::sub(to, from);
        let t: Vec3 = if self.time == 0.0 {
            // The system's seed counts twice here.
            let query = cx.random.reserve(3).wrapping_add(cx.random.seed());
            std::array::from_fn(|k| cx.random.drawn(query.wrapping_add(k as i32)))
        } else {
            let end = self.start + self.time;
            let t = if self.count {
                let t = part(progress.placed as f32, self.start, end);
                progress.placed = progress.placed.wrapping_add(1);
                t
            } else {
                part(born, self.start + progress.since, end + progress.since)
            };
            [t; 3]
        };
        std::array::from_fn(|k| span[k] * t[k] + from[k])
    }
}

impl Initializer for Warp {
    type State = Progress;

    fn access(&self) -> Access {
        let writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::RADIUS.set();
        Access { reads: writes | Attribute::CREATION_TIME.set(), writes, ..Access::default() }
    }

    fn restart(&self, progress: &mut Progress, cx: &mut StepCx) {
        *progress = Progress { since: cx.time.current, placed: 0 };
    }

    fn run(&self, progress: &mut Progress, cx: &mut StepCx, new: Range<usize>) {
        let mut ends = [self.ends[0].collection(cx), self.ends[1].collection(cx)];
        if let Some(point) = self.size_point {
            let by = cx.points.get(point).position;
            ends = ends.map(|end| math::mul(end, by));
        }
        for i in new {
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let size = self.size(progress, cx, born, ends);
            let frame = cx.points.born_at_frame(self.point, &cx.time, born);
            for (attribute, size) in [(Attribute::POSITION, size), (Attribute::PREVIOUS_POSITION, math::scale(size, self.previous_scale))] {
                let at = world(frame, math::mul(size, local(frame, cx.particles.vector(attribute, i))));
                cx.particles.set_vector(attribute, i, at);
            }
            if let Some(k) = self.radius {
                let radius = size[k] * cx.particles.float(Attribute::RADIUS, i);
                cx.particles.set_float(Attribute::RADIUS, i, radius);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 147780 to 1478F0
    #[test]
    fn a_part_runs_from_the_start_over_the_time() {
        assert_eq!([0.0, 1.0, 2.0, 3.0, 4.0].map(|x| part(x, 1.0, 3.0)), [0.0, 0.0, 0.5, 1.0, 1.0]);
        // Without a width it steps at the start.
        assert_eq!([part(0.9, 1.0, 1.0), part(1.0, 1.0, 1.0)], [0.0, 1.0]);
    }

    // 147A20 to 147C10: into the point's axes, scaled, and out again.
    #[test]
    fn a_place_is_scaled_round_the_point() {
        let turned = ControlPoint { position: [10.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
        let at = world(turned, math::mul([2.0, 3.0, 4.0], local(turned, [12.0, 1.0, 1.0])));
        assert_eq!(at, [16.0, 2.0, 4.0]);
        assert_eq!(world(turned, local(turned, [1.0, 2.0, 3.0])), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_time_running_backwards_turns_the_part_round() {
        assert_eq!(part(2.5, 3.0, 1.0), 0.25);
    }
}
