// Draws a forked bolt from one control point to another and gives it to the system as a snapshot.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::snapshot::{Column, Snapshot};

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_LightningSnapshotGenerator",
    list: List::PreEmission,
    engine: &[0x291C80, 0x2907C0, 0x291350, 0x290560, 0xA6880, 0x4D1A0, 0x369020],
    notes: &[],
    build,
};

/// Where the drawing stops short of a file that would never end; the engine does not.
const MOST: usize = 1 << 20;

struct Lightning {
    snapshot: usize,
    ends: [usize; 2],
    /// Below 0 for none.
    mid: i32,
    path: math::PathShape,
    saves_offset: bool,
    segments: FloatValue,
    offset: FloatValue,
    decay: FloatValue,
    recalculate: FloatValue,
    uv_scale: FloatValue,
    uv_offset: FloatValue,
    split_rate: FloatValue,
    recursion_scale: FloatValue,
    scales_distance: bool,
    distance_scale: FloatValue,
    scales_offset: bool,
    offset_scale: FloatValue,
    twist: FloatValue,
    towards_end: bool,
    radii: [FloatValue; 2],
    pool: FloatValue,
}

#[derive(Debug, Clone)]
struct Bolt {
    next: f32,
    /// How many points it has at least, set by the first one.
    count: Option<usize>,
}

impl Default for Bolt {
    fn default() -> Bolt {
        Bolt { next: f32::MIN_POSITIVE, count: None }
    }
}

/// One corner of the bolt; between two that are not hidden is a segment.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Corner {
    at: Vec3,
    radius: f32,
    alpha: f32,
    uv: f32,
    /// How many forks lie before it.
    depth: f32,
}

/// The inputs as numbers.
struct Shape {
    end: Vec3,
    uv_end: f32,
    passes: f32,
    split_rate: f32,
    recursion_scale: f32,
    distance_scale: Option<f32>,
    offset_scale: Option<f32>,
    twist: f32,
    towards_end: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = |b: &mut Build<'_>, field: &str| {
        let number = b.int(field)?;
        usize::try_from(number).map_err(|_| BuildError(Reason::Field { field: format!("{field} = {number}") }))
    };
    let snapshot = point(b, "m_nCPSnapshot")?;
    let (ends, mid, path) = b.object("m_PathParams", |o| {
        let ends = [point(o, "m_nStartControlPointNumber")?, point(o, "m_nEndControlPointNumber")?];
        let offsets = [o.vector("m_vStartPointOffset")?, o.vector("m_vMidPointOffset")?, o.vector("m_vEndOffset")?];
        let path = math::PathShape { offsets, bulge_control: o.int("m_nBulgeControl")?, bulge: o.float("m_flBulge")?, mid_point: o.float("m_flMidPoint")? };
        Ok((ends, o.int("m_nMidControlPointNumber")?, path))
    })?;
    let bolt = Lightning {
        snapshot,
        ends,
        mid,
        path,
        saves_offset: b.bool("m_bSaveOffset")?,
        segments: b.float_input("m_flSegments")?,
        offset: b.float_input("m_flOffset")?,
        decay: b.float_input("m_flOffsetDecay")?,
        recalculate: b.float_input("m_flRecalcRate")?,
        uv_scale: b.float_input("m_flUVScale")?,
        uv_offset: b.float_input("m_flUVOffset")?,
        split_rate: b.float_input("m_flSplitRate")?,
        recursion_scale: b.float_input("m_flRecursionSplitScale")?,
        scales_distance: b.bool("m_bScaleBranchDistance")?,
        distance_scale: b.float_input("m_flBranchDistanceScale")?,
        scales_offset: b.bool("m_bScaleBranchOffset")?,
        offset_scale: b.float_input("m_flBranchOffsetScale")?,
        twist: b.float_input("m_flBranchTwist")?,
        towards_end: b.choice("m_nBranchBehavior")? != 0,
        radii: [b.float_input("m_flRadiusStart")?, b.float_input("m_flRadiusEnd")?],
        pool: b.float_input("m_flDedicatedPool")?,
    };
    if bolt.saves_offset && bolt.can_be_filled_up() {
        b.differs(Reason::Unproven("past the last corner of the bolt the game saves whatever is in memory there"));
    }
    Ok(Built::operator(bolt))
}

/// Not above `most`; what is below 0 or no number is `least`.
fn limited(v: f32, least: f32, most: f32) -> f32 {
    if v >= least {
        v.min(most)
    } else {
        least
    }
}

fn length(v: Vec3) -> f32 {
    ((v[1] * v[1] + v[2] * v[2]) + v[0] * v[0]).sqrt()
}

/// From `-most` to `most`.
fn either_way(most: f32, random: &mut Random) -> f32 {
    (most - -most) * random.query() + -most
}

impl Shape {
    // `291C80`
    fn draw(&self, mut corners: Vec<Corner>, mut offset: f32, decay: f32, random: &mut Random) -> Vec<Corner> {
        let mut pass = 0;
        while self.passes > pass as f32 {
            let mut done = Vec::with_capacity(corners.len() * 2);
            let mut i = 0;
            while let Some(&a) = corners.get(i) {
                done.push(a);
                i += 1;
                let next = corners.get(i).copied().filter(|b| a.alpha != 0.0 && b.alpha != 0.0);
                if let Some(b) = next.filter(|_| done.len() + (corners.len() - i) < MOST) {
                    self.bend(&mut done, &mut corners, [a, b], offset, random);
                }
            }
            corners = done;
            offset *= decay;
            pass += 1;
        }
        corners
    }

    /// Puts a corner between two, after those `done`, and perhaps a fork at it, behind all that are left.
    fn bend(&self, done: &mut Vec<Corner>, left: &mut Vec<Corner>, [a, b]: [Corner; 2], offset: f32, random: &mut Random) {
        let offset = self.distance_scale.map_or(offset, |s| offset / (s * a.depth));
        let along = math::sub(b.at, a.at);
        let along = if length(along) == 0.0 { [0.0, 0.0, 1.0] } else { math::unit(along) };
        let aside = math::unit(math::cross(along, a.at));
        let (ball, _) = math::ball([random.query(), random.query(), random.query()]);
        let shift = either_way(offset, random) / a.depth;
        let at = std::array::from_fn(|k| {
            let s = shift * aside[k];
            ((ball[k] * offset - s) * 0.5 + s) + (b.at[k] + a.at[k]) * 0.5
        });
        let new = Corner { at, radius: (b.radius + a.radius) * 0.5, alpha: 1.0, uv: (b.uv + a.uv) * 0.5, depth: a.depth };
        done.push(new);
        let part = if self.recursion_scale == 1.0 { 1.0 } else { (1.0 - a.depth / self.passes) * self.recursion_scale };
        if self.split_rate * part / a.depth > random.query() {
            // The first segment of all as it is now.
            let first = match done[..] {
                [a, b, ..] => length(math::sub(a.at, b.at)),
                _ => 0.0,
            };
            left.extend(self.fork(first, a.at, new, offset, random));
        }
    }

    // `291350`
    fn fork(&self, first: f32, before: Vec3, new: Corner, offset: f32, random: &mut Random) -> [Corner; 6] {
        let depth = new.depth + 1.0;
        let scale = self.offset_scale.map_or(1.0, |s| depth * s);
        let (ball, _) = math::ball([random.query(), random.query(), random.query()]);
        // The way left to the end.
        let left = length(std::array::from_fn(|k| new.at[k] - ((new.at[k] - self.end[k]) * 0.75 + self.end[k])));
        let far = (left * 0.75 + first * 0.75) * 0.5;
        let along = math::unit(math::sub(new.at, before));
        let to_end = math::unit(math::sub(self.end, new.at));
        let shift = either_way(offset, random);
        let tip = std::array::from_fn(|k| {
            if self.towards_end {
                let way = (along[k] - to_end[k]) * self.twist + to_end[k];
                (way * far + new.at[k]) + (shift * ball[k]) * scale
            } else {
                (along[k] * far + new.at[k]) + ((ball[k] * self.twist) * shift) * scale
            }
        });
        let gap = Corner { radius: 0.0, alpha: 0.0, depth: -1.0, ..new };
        let end = Corner { at: tip, radius: 0.0, alpha: 1.0, uv: (self.uv_end - new.uv) * 0.5 + new.uv, depth };
        let over = Corner { alpha: 0.0, depth: -1.0, ..end };
        [gap, gap, Corner { alpha: 1.0, depth, ..new }, end, over, over]
    }
}

/// How far each corner is along the bolt, which is bent to a curve with the corners on it (`2925E0` of build 27678042).
/// Nothing without a length.
fn onto_curve([start, mid, end]: [Vec3; 3], corners: &mut [Corner]) -> Option<Vec<f32>> {
    let d = math::sub(end, start);
    let (far, dir) = (length(d), math::unit(d));
    if far.is_nan() || far <= 0.000001 {
        return None;
    }
    let off: Vec3 = std::array::from_fn(|k| mid[k] - (d[k] * 0.5 + start[k]));
    let bent = (off[1] * off[1] + off[0] * off[0]) + off[2] * off[2] > 0.000001;
    let shares = corners.iter_mut().map(|corner| {
        let r = math::sub(corner.at, start);
        let along = (dir[1] * r[1] + dir[2] * r[2]) + dir[0] * r[0];
        let t = limited(along / far, 0.0, 1.0);
        if bent {
            let aside = std::array::from_fn(|k| r[k] - dir[k] * along);
            let a: Vec3 = std::array::from_fn(|k| (mid[k] - start[k]) * t + start[k]);
            let way: Vec3 = std::array::from_fn(|k| ((end[k] - mid[k]) * t + mid[k]) - a[k]);
            let heading = if length(way) == 0.0 { dir } else { math::unit(way) };
            let (aside, over) = (math::rotate(arc(dir, heading), aside), along - far * t);
            corner.at = std::array::from_fn(|k| ((way[k] * t + a[k]) + over * heading[k]) + aside[k]);
        }
        t
    });
    Some(shares.collect())
}

/// The shortest turn from one direction to another (`369020`).
fn arc(from: Vec3, to: Vec3) -> math::Quat {
    let half: Vec3 = std::array::from_fn(|k| (from[k] + to[k]) * 0.5);
    let [x, y, z] = half.map(|c| c * c);
    // Straight back has no middle: any turn by half a circle does.
    let back = (x + y) + z <= f32::EPSILON;
    math::unit_rotation(if back && from[0].abs() <= 0.5 {
        [0.0, from[2], -from[1], 0.0]
    } else if back {
        [from[1], -from[0], 0.0, 0.0]
    } else {
        let [x, y, z] = math::cross(from, half);
        [x, y, z, (half[0] * from[0] + half[1] * from[1]) + half[2] * from[2]]
    })
}

impl Lightning {
    /// Whether the snapshot can have more places than the bolt has corners.
    fn can_be_filled_up(&self) -> bool {
        match self.pool.literal().map(truncate) {
            // A bolt has four at least.
            Some(1..=4) => false,
            Some(pool) if pool > 0 => true,
            // As many as the first bolt had, which only a later one can be short of.
            Some(_) => {
                let once = self.recalculate.literal().is_some_and(|wait| wait < 0.0);
                let same = self.segments.literal().is_some() && self.split_rate.literal().is_some_and(|rate| rate <= 0.0);
                !once && !same
            }
            None => true,
        }
    }

    /// Between the last frame and this one at its very end, which can differ from the point by rounding (`4D1A0`).
    fn curve(&self, cx: &StepCx) -> [Vec3; 3] {
        let place = |p: usize| {
            let (now, before) = (cx.points.get(p).position, cx.points.previous(p).position);
            if cx.time.dt == 0.0 {
                now
            } else {
                std::array::from_fn(|k| (now[k] - before[k]) + before[k])
            }
        };
        let through = usize::try_from(self.mid).ok().map(place);
        let forward = cx.points.get(self.ends[usize::from(self.path.bulge_control == 2)]).forward;
        self.path.curve(self.ends.map(place), through, forward, [0, 1, 2].map(|k| cx.random.drawn(k)))
    }

    /// The corners and where each lies along the path, if that is saved.
    fn corners(&self, bolt: &mut Bolt, cx: &mut StepCx) -> (Vec<Corner>, Option<Vec<Vec3>>) {
        let passes = limited(self.segments.collection(cx), 0.0, 8.0);
        let offset = self.offset.collection(cx);
        let decay = self.decay.collection(cx);
        let split_rate = limited(self.split_rate.collection(cx), 0.0, 0.25);
        let recursion_scale = limited(self.recursion_scale.collection(cx), 0.0, 10.0);
        let distance_scale = limited(self.distance_scale.collection(cx), 0.0001, 100.0);
        let offset_scale = limited(self.offset_scale.collection(cx), 0.0, 100.0);
        let uv_scale = self.uv_scale.collection(cx);
        let twist = self.twist.collection(cx);
        let uv = self.uv_offset.collection(cx);
        let radii = self.radii.each_ref().map(|r| r.collection(cx));
        let pool = truncate(self.pool.collection(cx));
        let [start, mid, end] = self.curve(cx);
        let shape = Shape {
            end,
            uv_end: uv + uv_scale,
            passes,
            split_rate,
            recursion_scale,
            distance_scale: self.scales_distance.then_some(distance_scale),
            offset_scale: self.scales_offset.then_some(offset_scale),
            twist,
            towards_end: self.towards_end,
        };
        let first = Corner { at: start, radius: radii[0], alpha: 1.0, uv, depth: 1.0 };
        let last = Corner { at: end, radius: radii[1], uv: shape.uv_end, ..first };
        let over = Corner { radius: 0.0, alpha: 0.0, depth: -1.0, ..last };
        let mut corners = shape.draw(vec![first, last, over, over], offset, decay, &mut cx.random);
        let shares = onto_curve([start, mid, end], &mut corners);
        let saved = shares.filter(|_| self.saves_offset).map(|shares| {
            let ends = self.ends.map(|p| p as f32);
            shares.into_iter().map(|t| [t, ends[0], ends[1]]).collect()
        });
        let count = *bolt.count.get_or_insert(usize::try_from(pool).ok().filter(|p| *p > 0).unwrap_or(corners.len()));
        // More than the system has particles is cut off anyway.
        let (most, unused) = (cx.particles.capacity(), Corner { uv: 0.0, ..over });
        corners.resize(corners.len().max(count.min(most)), unused);
        corners.truncate(most);
        (corners, saved)
    }
}

impl Operator for Lightning {
    type State = Bolt;

    fn access(&self) -> Access {
        Access::default()
    }

    // The strength is not used.
    fn run(&self, bolt: &mut Bolt, cx: &mut StepCx, _: f32) {
        if cx.time.current <= bolt.next {
            return;
        }
        let wait = self.recalculate.collection(cx);
        bolt.next = if wait >= 0.0 { wait + cx.time.current } else { f32::MAX };
        let (corners, saved) = self.corners(bolt, cx);
        let floats = |f: fn(&Corner) -> f32| Column::Float(corners.iter().map(f).collect());
        let mut columns =
            vec![(0, Column::Vector(corners.iter().map(|c| c.at).collect())), (3, floats(|c| c.radius)), (16, floats(|c| c.alpha)), (18, floats(|c| c.uv))];
        columns.extend(saved.map(|mut saved| {
            saved.resize(corners.len(), [0.0; 3]);
            (15, Column::Vector(saved))
        }));
        if let Ok(snapshot) = Snapshot::from_columns(columns) {
            cx.write_snapshot(self.snapshot, snapshot);
        }
    }
}
