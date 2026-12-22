// Places each new particle on a curve between control points, at a part of the way an input gives.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_CreateAlongPath", list: List::Initializers, engine: &[0x14B060, 0x4D1A0], notes: &[], build };

struct AlongPath {
    spread: FloatValue,
    part: FloatValue,
    /// Whether each particle picks a pair of neighbouring points from the start to the end.
    random_points: bool,
    save: bool,
    start: i32,
    mid: i32,
    end: i32,
    shape: math::PathShape,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let spread = b.float_input("m_fMaxDistance")?;
    let part = b.float_input("m_fT")?;
    let random_points = b.bool("m_bUseRandomCPs")?;
    let save = b.bool("m_bSaveOffset")?;
    // The class's own end offset is never read; the path's is.
    b.ignore(&["m_vEndOffset"]);
    let path = b.object("m_PathParams", |o| {
        let start = o.int("m_nStartControlPointNumber")?.clamp(0, 63);
        let mid = o.int("m_nMidControlPointNumber")?.clamp(-1, 63);
        let end = o.int("m_nEndControlPointNumber")?.clamp(0, 63);
        let bulge = (o.int("m_nBulgeControl")?, o.float("m_flBulge")?, o.float("m_flMidPoint")?);
        let offsets = [o.vector("m_vStartPointOffset")?, o.vector("m_vMidPointOffset")?, o.vector("m_vEndOffset")?];
        Ok((start, mid, end, bulge, offsets))
    })?;
    let (start, mid, end, (bulge_control, bulge, mid_point), offsets) = path;
    let shape = math::PathShape { offsets, bulge_control, bulge, mid_point };
    Ok(Built::initializer(AlongPath { spread, part, random_points, save, start, mid, end, shape }))
}

/// Where a point was at a particle's birth, between the frame before and now.
fn at_birth(cx: &StepCx, point: i32, born: f32) -> Vec3 {
    let point = point.clamp(0, 63) as usize;
    let now = cx.points.get(point).position;
    let time = cx.time;
    if time.dt == 0.0 {
        return now;
    }
    let part = ((time.dt - (time.current - born)) / time.dt).max(0.0);
    let before = cx.points.previous(point).position;
    std::array::from_fn(|k| (now[k] - before[k]) * part + before[k])
}

/// A point of the curve with its middle, `t` of the way along.
fn on_curve([start, mid, end]: [Vec3; 3], t: f32) -> Vec3 {
    std::array::from_fn(|k| {
        let a = (mid[k] - start[k]) * t + start[k];
        let b = (end[k] - mid[k]) * t + mid[k];
        (b - a) * t + a
    })
}

/// The end of the pair of points a draw picks between `start` and `end`.
fn picked(start: i32, end: i32, draw: f32) -> i32 {
    let first = start + 1;
    first + math::truncate((end - first + 1) as f32 * draw)
}

impl Initializer for AlongPath {
    type State = ();

    fn access(&self) -> Access {
        let writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::HITBOX_RELATIVE.set();
        Access { reads: Attribute::CREATION_TIME.set(), writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        // Both are evaluated for all particles, and the new ones take the values of the first (`14B390`).
        let spread = self.spread.reader_of_all(cx);
        let part = self.part.reader_of_all(cx);
        for i in new {
            let (far, t) = (spread.at(cx, i), part.at(cx, i));
            let [mut from, mut to] = [self.start, self.end];
            if self.random_points {
                let draw = cx.random.query();
                to = picked(self.start, self.end, draw);
                from = to - 1;
            }
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let ends = [at_birth(cx, from, born), at_birth(cx, to, born)];
            let through = (self.mid >= 0).then(|| at_birth(cx, self.mid, born));
            let forward = cx.points.get(if self.shape.bulge_control == 2 { to } else { from }.clamp(0, 63) as usize).forward;
            // Drawn at the system's seed itself, without counting.
            let curve = self.shape.curve(ends, through, forward, [0, 1, 2].map(|k| cx.random.drawn(k)));
            let on = on_curve(curve, t);
            let query = cx.random.reserve(3);
            let low = -far;
            let position: Vec3 = std::array::from_fn(|k| on[k] + ((far - low) * cx.random.drawn(query.wrapping_add(k as i32)) + low));
            cx.particles.set_vector(Attribute::POSITION, i, position);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, position);
            if self.save {
                cx.particles.set_vector(Attribute::HITBOX_RELATIVE, i, [t, from as f32, to as f32]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CURVE: [Vec3; 3] = [[0.0; 3], [4.0, 8.0, 0.0], [8.0, 0.0, 0.0]];

    // 14BA10 to 14BB60
    #[test]
    fn a_part_of_the_way_lies_on_the_curve() {
        assert_eq!(on_curve(CURVE, 0.0), [0.0; 3]);
        assert_eq!(on_curve(CURVE, 0.5), [4.0, 4.0, 0.0]);
        assert_eq!(on_curve(CURVE, 1.0), [8.0, 0.0, 0.0]);
    }

    #[test]
    fn parts_past_the_ends_go_on_along_the_curve() {
        assert_eq!(on_curve(CURVE, 1.5), [12.0, -12.0, 0.0]);
    }

    // 14B7F0 to 14B850
    #[test]
    fn a_draw_picks_a_neighbouring_pair() {
        assert_eq!([0.0, 0.3, 0.999].map(|r| picked(2, 5, r)), [3, 3, 5]);
        assert_eq!(picked(0, 4, 0.5), 3);
    }
}
