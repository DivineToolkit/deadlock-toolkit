// Keeps particles within a distance of their place on a curve between control points.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_ConstrainDistanceToPath", list: List::Constraints, engine: &[0xEB6F0, 0xEB650, 0x4D1A0], notes: &[], build };

struct ToPath {
    min: f32,
    /// At the start, the middle and the end; the last two below 0 take the one before them.
    max: [f32; 3],
    travel_time: f32,
    scale: Attribute,
    part: Attribute,
    start: i32,
    mid: i32,
    end: i32,
    shape: math::PathShape,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let min = b.float("m_fMinDistance")?;
    // Raised to the least distance when the file is loaded.
    let max = [b.float("m_flMaxDistance0")?, b.float("m_flMaxDistanceMid")?, b.float("m_flMaxDistance1")?].map(|v| v.max(min));
    let travel_time = b.float("m_flTravelTime")?;
    let scale = b.attribute("m_nFieldScale")?;
    let part = b.attribute("m_nManualTField")?;
    let (start, mid, end, shape) = b.object("m_PathParameters", |o| {
        let start = o.int("m_nStartControlPointNumber")?.clamp(0, 63);
        let mid = o.int("m_nMidControlPointNumber")?.clamp(-1, 63);
        let end = o.int("m_nEndControlPointNumber")?.clamp(0, 63);
        let offsets = [o.vector("m_vStartPointOffset")?, o.vector("m_vMidPointOffset")?, o.vector("m_vEndOffset")?];
        let shape = math::PathShape { offsets, bulge_control: o.int("m_nBulgeControl")?, bulge: o.float("m_flBulge")?, mid_point: o.float("m_flMidPoint")? };
        Ok((start, mid, end, shape))
    })?;
    Ok(Built::constraint(ToPath { min, max, travel_time, scale, part, start, mid, end, shape }))
}

/// The greatest distance along the curve.
#[derive(Debug, Clone, Copy)]
struct Reach {
    start: f32,
    /// From the start to the middle and from the middle to the end.
    rise: [f32; 2],
    middle: f32,
    uniform: bool,
    most: f32,
}

impl Reach {
    fn new([start, mid, end]: [f32; 3]) -> Reach {
        let middle = if mid >= 0.0 { mid } else { start };
        let last = if end >= 0.0 { end } else { middle };
        let uniform = (mid < 0.0 || mid == start) && (end < 0.0 || end == start);
        Reach { start, rise: [middle - start, last - middle], middle, uniform, most: start.max(middle.max(last)) }
    }

    fn at(&self, t: f32) -> f32 {
        let first = t * self.rise[0] + self.start;
        (t * self.rise[1] + self.middle - first) * t + first
    }
}

/// A point of the curve with its middle, `t` of the way along.
fn on_curve([start, mid, end]: [Vec3; 3], t: f32) -> Vec3 {
    std::array::from_fn(|k| {
        let a = t * (mid[k] - start[k]) + start[k];
        let b = t * (end[k] - mid[k]) + mid[k];
        (b - a) * t + a
    })
}

/// Four neighbours at once: moves those nearer than `min` or farther than the reach from their target, and says whether
/// there was one. `far` is what the four before left, and stays when one of these is beyond the greatest reach of all.
fn hold(at: &mut [Vec3; 4], to: [Vec3; 4], t: [f32; 4], min: f32, reach: Reach, far: &mut [f32; 4], reciprocal: Reciprocal) -> bool {
    let d: [Vec3; 4] = std::array::from_fn(|k| math::sub(at[k], to[k]));
    let squares = d.map(|[x, y, z]| z * z + (y * y + x * x));
    let mut over = squares.map(|s| reach.most * reach.most < s);
    if !reach.uniform && !over.contains(&true) {
        *far = t.map(|t| reach.at(t));
        over = std::array::from_fn(|k| far[k] * far[k] < squares[k]);
    }
    let near = squares.map(|s| s < min * min);
    let mut any = false;
    for k in 0..4 {
        if !(near[k] || over[k]) {
            continue;
        }
        any = true;
        let square = squares[k];
        let safe = if square.abs() < f32::MIN_POSITIVE { f32::from_bits(f32::EPSILON.to_bits() | square.to_bits()) } else { square };
        let root = reciprocal.root(safe);
        let per = (root * (3.0 - (root * root) * square)) * 0.5;
        let distance = if near[k] { min } else { far[k] };
        at[k] = std::array::from_fn(|c| (per * d[k][c]) * distance + to[k][c]);
    }
    any
}

impl ToPath {
    fn curve(&self, cx: &StepCx) -> [Vec3; 3] {
        let now = |point: i32| {
            let (now, before) = (cx.points.get(point as usize).position, cx.points.previous(point as usize).position);
            // Between the last frame and this one at its very end, which can differ from the point by rounding.
            if cx.time.dt == 0.0 {
                now
            } else {
                std::array::from_fn(|k| (now[k] - before[k]) + before[k])
            }
        };
        let through = (self.mid >= 0).then(|| now(self.mid));
        let forward = cx.points.get(if self.shape.bulge_control == 2 { self.end } else { self.start } as usize).forward;
        self.shape.curve([now(self.start), now(self.end)], through, forward, [0, 1, 2].map(|k| cx.random.drawn(k)))
    }

    /// The part of the way a particle is at.
    fn part_of(&self, cx: &StepCx, i: usize) -> f32 {
        if self.part != Attribute::UNUSED {
            return cx.particles.float(self.part, i);
        }
        let scale = if self.scale == Attribute::UNUSED { 1.0 } else { cx.particles.float(self.scale, i) };
        let time = self.travel_time * scale;
        let per = 1.0 / if time > f32::EPSILON { time } else { f32::EPSILON };
        let t = (cx.time.current - cx.particles.float(Attribute::CREATION_TIME, i)) * per;
        if 1.0 < t {
            1.0
        } else {
            t
        }
    }
}

impl Constraint for ToPath {
    type State = ();

    fn access(&self) -> Access {
        let position = Attribute::POSITION.set();
        let reads = position | Attribute::CREATION_TIME.set() | self.scale.set() | self.part.set();
        Access { reads, writes: position, ..Access::default() }
    }

    fn enforce(&self, _: &mut (), cx: &mut StepCx) -> bool {
        let curve = self.curve(cx);
        let reach = Reach::new(self.max);
        let mut far = [reach.most; 4];
        let mut moved = false;
        for first in (0..cx.particles.lanes()).step_by(4) {
            let lanes: [usize; 4] = std::array::from_fn(|k| first + k);
            let t = lanes.map(|i| self.part_of(cx, i));
            let to = t.map(|t| on_curve(curve, t));
            let mut at = lanes.map(|i| cx.particles.vector(Attribute::POSITION, i));
            if hold(&mut at, to, t, self.min, reach, &mut far, cx.reciprocal) {
                moved = true;
                for (i, p) in lanes.into_iter().zip(at) {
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

    fn held(at: [Vec3; 4], t: f32, min: f32, max: [f32; 3], far: &mut [f32; 4]) -> ([Vec3; 4], bool) {
        let mut at = at;
        let any = hold(&mut at, [[10.0, 0.0, 0.0]; 4], [t; 4], min, Reach::new(max), far, Reciprocal::Exact);
        (at, any)
    }

    fn near(a: &[Vec3], b: &[Vec3]) -> bool {
        a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-5)
    }

    // EBBD0 to EBD30
    #[test]
    fn only_those_out_of_reach_move() {
        let at = [[10.0, 3.0, 0.0], [10.0, 0.0, 30.0], [10.0, -1.0, 0.0], [15.0, 0.0, 0.0]];
        let (to, any) = held(at, 0.0, 2.0, [5.0, -1.0, -1.0], &mut [5.0; 4]);
        assert!(any);
        assert!(near(&to, &[at[0], [10.0, 0.0, 5.0], [10.0, -2.0, 0.0], at[3]]), "{to:?}");
        assert!(!held([[10.0, 3.0, 0.0]; 4], 0.0, 2.0, [5.0, -1.0, -1.0], &mut [5.0; 4]).1);
    }

    #[test]
    fn a_distance_that_differs_follows_the_part_of_the_way() {
        // 8 at the start, 2 in the middle, 4 at the end: halfway the parabola gives (3 - 5) / 2 + 5 = 4.
        assert_eq!(Reach::new([8.0, 2.0, 4.0]).at(0.5), 4.0);
        let mut far = [8.0; 4];
        let (to, _) = held([[10.0, 6.0, 0.0]; 4], 0.5, 0.0, [8.0, 2.0, 4.0], &mut far);
        assert!(near(&to[..1], &[[10.0, 4.0, 0.0]]) && far == [4.0; 4], "{to:?}");
    }

    #[test]
    fn four_with_one_beyond_all_keep_the_distance_of_the_four_before() {
        let mut far = [3.0; 4];
        let (to, _) = held([[10.0, 20.0, 0.0], [10.0, 6.0, 0.0], [10.0; 3], [10.0; 3]], 0.5, 0.0, [8.0, 2.0, 4.0], &mut far);
        assert!(near(&to[..2], &[[10.0, 3.0, 0.0], [10.0, 6.0, 0.0]]), "{to:?}");
        assert_eq!(far, [3.0; 4]);
    }

    #[test]
    fn one_on_its_target_stays_there() {
        let (to, any) = held([[10.0, 0.0, 0.0]; 4], 0.0, 1.0, [5.0, -1.0, -1.0], &mut [5.0; 4]);
        assert!(any);
        assert_eq!(to, [[10.0, 0.0, 0.0]; 4]);
    }
}
