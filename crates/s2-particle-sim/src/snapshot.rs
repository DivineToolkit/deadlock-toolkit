//! Snapshots at control points: particles stored in a file, which effects start with or place their own by.

use std::sync::Arc;

pub use s2_particle::snapshot::{Column, Snapshot};

use crate::attribute::{Attribute, AttributeKind};
use crate::math::{self, Reciprocal, Vec3, IDENTITY_ROWS};
use crate::op::StepCx;
use crate::point::{ControlPoint, POINTS};
use crate::random::Random;
use crate::step::Sim;
use crate::store::Cell;

/// The snapshots of one system, by control point.
#[derive(Debug, Clone, Default)]
pub(crate) struct Snapshots {
    points: Vec<Option<(Arc<Snapshot>, i32)>>,
}

/// The version of every snapshot the engine has read from a file; each change of its contents counts one more (`1FDE0`).
const FROM_FILE: i32 = 4;

impl Sim {
    /// Puts a snapshot at a control point, or takes it away, for this system and all below it (`36370`); false past the
    /// last point. A restart leaves it there.
    ///
    /// [`Effect::with_snapshots`](crate::Effect::with_snapshots) does it for those the effect's files name. Another one put
    /// there while the effect runs is not a change that `m_bResetSnapshotIndexOnChanges` heeds, because all snapshots from
    /// files count as one version; [`change_snapshot`](Sim::change_snapshot) is, and so is one put there after that.
    pub fn set_snapshot(&mut self, point: usize, snapshot: Option<Arc<Snapshot>>) -> bool {
        self.cx.put_snapshot(point, snapshot.map(|s| (s, FROM_FILE)))
    }

    /// Gives the snapshot at a control point other contents, for this system and all below it, as the game does with those
    /// it makes itself. Emitters with `m_bResetSnapshotIndexOnChanges` then begin with it anew. False when there is none.
    pub fn change_snapshot(&mut self, point: usize, contents: Arc<Snapshot>) -> bool {
        let Some(version) = self.cx.snapshot_version(point) else { return false };
        self.cx.put_snapshot(point, Some((contents, version.wrapping_add(1))))
    }
}

impl StepCx {
    /// Puts a snapshot a function made at a control point, for this system and all below it. Each one is a change.
    pub fn write_snapshot(&mut self, point: usize, contents: Snapshot) -> bool {
        let version = self.snapshot_version(point).map_or(1, |v| v.wrapping_add(1));
        self.put_snapshot(point, Some((Arc::new(contents), version)))
    }

    fn put_snapshot(&mut self, point: usize, snapshot: Option<(Arc<Snapshot>, i32)>) -> bool {
        self.each_child(|c| _ = c.cx.put_snapshot(point, snapshot.clone()));
        if point >= POINTS {
            return false;
        }
        let points = &mut self.snapshots.points;
        if points.len() <= point {
            points.resize(point + 1, None);
        }
        if let Some(at) = points.get_mut(point) {
            *at = snapshot;
        }
        true
    }

    /// The snapshot at a control point.
    pub fn snapshot(&self, point: usize) -> Option<&Arc<Snapshot>> {
        self.snapshots.points.get(point)?.as_ref().map(|(s, _)| s)
    }

    /// What tells whether its contents changed.
    pub fn snapshot_version(&self, point: usize) -> Option<i32> {
        self.snapshots.points.get(point)?.as_ref().map(|(_, version)| *version)
    }
}

/// The entry of a snapshot's column that goes into the attribute `to`; `None` when there is no such column or it holds
/// another kind (`15C910`).
#[doc(hidden)]
pub fn stored(snapshot: &Snapshot, from: Attribute, to: Attribute, i: usize) -> Option<Cell> {
    let column = u8::try_from(from.index()).ok()?;
    match to.kind() {
        AttributeKind::Float => snapshot.float(column, i).map(Cell::Float),
        AttributeKind::Vector => snapshot.vector(column, i).map(Cell::Vector),
        _ => snapshot.int(column, i).map(Cell::Int),
    }
}

/// One of `count` entries at random: by the system's counter, or by a seed of its own and the draws made with it.
#[doc(hidden)]
pub fn drawn_entry(random: &mut Random, seed: i32, draws: &mut i32, count: usize) -> usize {
    let draw = if seed == 0 {
        random.query()
    } else {
        let index = random.seed().wrapping_add(*draws).wrapping_add(seed);
        *draws = draws.wrapping_add(1);
        random.at(index)
    };
    usize::try_from(math::truncate(count as f32 * draw)).unwrap_or(0)
}

/// Goes through a snapshot's entries, one particle after another, as the skinned classes do.
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct Steps {
    pub count: usize,
    pub step: i32,
    /// What is added, besides going round, each time the end is passed.
    pub per_round: i32,
}

impl Steps {
    /// The entry a number read for a particle stands for.
    pub fn named(&self, number: f32) -> usize {
        math::truncate(number) as u32 as usize % self.count.max(1)
    }

    /// The entry at `next`, which goes on.
    pub fn take(&self, next: &mut u32) -> usize {
        let count = (self.count as u32).max(1);
        if *next >= count {
            *next = next.wrapping_add((self.per_round as u32).wrapping_mul(*next / count)) % count;
        }
        let entry = *next as usize;
        *next = next.wrapping_add(self.step as u32);
        entry
    }
}

/// The space of a control point, with the length of its axes (`498A0`).
#[derive(Debug, Clone, Copy, PartialEq)]
#[doc(hidden)]
pub struct Space {
    pub rows: [Vec3; 3],
    pub at: Vec3,
}

impl Space {
    pub const WORLD: Space = Space { rows: IDENTITY_ROWS, at: [0.0; 3] };

    pub fn of(p: &ControlPoint) -> Space {
        Space { rows: std::array::from_fn(|k| [p.forward[k], p.left[k], p.up[k]]), at: p.position }
    }

    pub fn of_matrix(m: &math::Matrix) -> Space {
        Space { rows: m.map(|[x, y, z, _]| [x, y, z]), at: m.map(|r| r[3]) }
    }

    /// The length of its longest axis (`365A40`).
    pub fn largest(&self) -> f32 {
        let [x, y, z] = self.rows;
        let length = |k: usize| ((x[k] * x[k] + y[k] * y[k]) + z[k] * z[k]).sqrt();
        length(0).max(length(1)).max(length(2))
    }

    /// Takes a normal out of the space, with length 1.
    pub fn normal(&self, n: Vec3, reciprocal: Reciprocal) -> Vec3 {
        let v = math::turn(&self.rows, n);
        let square = ((v[0] * v[0] + f32::EPSILON) + v[1] * v[1]) + v[2] * v[2];
        math::scale(v, reciprocal.refined_root(square))
    }

    /// The same for directions.
    pub fn at_origin(self) -> Space {
        Space { at: [0.0; 3], ..self }
    }

    /// Takes a vector out of the space (`367140`).
    pub fn place(&self, [x, y, z]: Vec3) -> Vec3 {
        std::array::from_fn(|k| (y * self.rows[k][1] + self.at[k]) + (x * self.rows[k][0] + z * self.rows[k][2]))
    }

    /// Takes one of the angles pitch, yaw and roll, in radians, out of the space: the others are 0 (`366C90`, `366980`).
    pub fn angle(&self, which: usize, angle: f32) -> f32 {
        let mut angles = [0.0; 3];
        if let Some(a) = angles.get_mut(which) {
            *a = angle * 57.295776;
        }
        let own = math::rows_of_angles(angles);
        let rows = self.rows.map(|m| std::array::from_fn(|k| (m[2] * own[2][k] + m[1] * own[1][k]) + m[0] * own[0][k]));
        math::angles_of_rows(&rows).get(which).map_or(0.0, |a| a * 0.017453292)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 365A40
    #[test]
    fn the_longest_axis_of_a_space_counts() {
        let with = |[x, y, z]: Vec3| Space { rows: [[x, 0.0, 0.0], [0.0, y, 0.0], [0.0, 0.0, z]], at: [0.0; 3] }.largest();
        assert_eq!([[1.0, 3.0, 2.0], [2.0, 1.0, 3.0], [3.0, 2.0, 1.0]].map(with), [3.0; 3]);
        // The axes are the columns.
        assert_eq!(Space { rows: [[3.0, 0.0, 0.0], [4.0, 1.0, 0.0], [0.0, 0.0, 1.0]], at: [0.0; 3] }.largest(), 5.0);
    }
}
