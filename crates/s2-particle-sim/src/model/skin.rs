//! Points of a model carried along by its bones.

use std::sync::Arc;

use super::{HitboxInput, Placed};
use crate::math::{self, Matrix, Vec3};
use crate::op::StepCx;

/// The bones of the model at a control point, now and the time before.
#[derive(Debug, Clone)]
pub struct Skin {
    now: Vec<Matrix>,
    before: Vec<Matrix>,
    count: usize,
    count_before: usize,
    /// The bone of each name a snapshot has.
    names: Vec<usize>,
    /// Since the time before, in seconds; `None` when that is not known yet.
    pub since: Option<f32>,
}

impl StepCx {
    /// The bones of what stands at a control point (`4EB80`). `names` are those a snapshot goes by; a name the model does not
    /// have means the first bone.
    pub fn skin(&mut self, point: usize, names: &[String]) -> Option<Skin> {
        let bones = self.hitboxes(&HitboxInput { point: Some(point), set: String::new(), bones: true, or_bounds: false }, false)?;
        let model = self.models.at(point)?.model.clone();
        let shape = model.as_deref().map_or(&[][..], |m| &m.bones);
        // The game keeps these with the model; here they come from where its bones are at rest.
        let back: Vec<Matrix> = shape.iter().map(|b| b.bind.back().matrix()).collect();
        let skin = |all: &Arc<[Placed]>| all.iter().zip(&back).map(|(b, back)| math::after(&b.transform.matrix(), back)).collect();
        let named = |name: &String| shape.iter().position(|b| b.name.eq_ignore_ascii_case(name)).unwrap_or(0);
        Some(Skin {
            now: skin(&bones.now),
            before: skin(&bones.before),
            count: bones.now.len(),
            count_before: bones.before.len(),
            names: if model.is_some() { names.iter().map(named).collect() } else { Vec::new() },
            since: (bones.time_before != -1.0).then_some(bones.time - bones.time_before),
        })
    }
}

impl Skin {
    /// Whether nothing at all stands at the point, not even a place.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Whether there are as many bones as before, so that each has moved.
    pub fn has_moved(&self) -> bool {
        self.count != 0 && self.count == self.count_before
    }

    /// The model's bones a snapshot's entry names (`15ECB0`).
    pub fn bones(&self, named: [u16; 4]) -> [u16; 4] {
        named.map(|n| {
            if n == u16::MAX || self.count == 0 {
                return u16::MAX;
            }
            let bone = usize::from(n).checked_rem(self.names.len()).and_then(|k| self.names.get(k)).copied().unwrap_or(n.into());
            (bone % self.count) as u16
        })
    }

    /// What takes a point of the model at rest to where the bones have it now; `None` when it hangs on none of them (`A3F10`).
    pub fn now(&self, bones: [u16; 4], weights: Vec3) -> Option<Matrix> {
        sum(&self.now, |_| true, bones, weights)
    }

    /// Now and the time before, by the bones there were both times.
    pub fn both(&self, bones: [u16; 4], weights: Vec3) -> Option<[Matrix; 2]> {
        let known = |k: usize| k < self.before.len();
        Some([sum(&self.now, known, bones, weights)?, sum(&self.before, |k| k < self.now.len(), bones, weights)?])
    }
}

fn sum(all: &[Matrix], also: impl Fn(usize) -> bool, bones: [u16; 4], [a, b, c]: Vec3) -> Option<Matrix> {
    let weights = [a, b, c, (((1.0 - a) - b) - c).clamp(0.0, 1.0)];
    let mut parts = bones.into_iter().zip(weights).filter_map(|(k, w)| Some((all.get(usize::from(k)).filter(|_| also(k.into()))?, w)));
    let (first, weight) = parts.next()?;
    let mut rest = parts.peekable();
    // One alone counts in full, whatever its weight.
    if rest.peek().is_none() {
        return Some(*first);
    }
    let scaled = first.map(|r| r.map(|v| v * weight));
    Some(rest.fold(scaled, |sum, (m, w)| std::array::from_fn(|r| std::array::from_fn(|k| sum[r][k] + m[r][k] * w))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::point::Transform;

    fn moved(x: f32) -> Matrix {
        Transform { position: [x, 0.0, 0.0], ..Transform::IDENTITY }.matrix()
    }

    fn skin(now: Vec<Matrix>, before: Vec<Matrix>, names: Vec<usize>) -> Skin {
        let (count, count_before) = (now.len(), before.len());
        Skin { now, before, count, count_before, names, since: None }
    }

    const NONE: u16 = u16::MAX;

    // A3F10, run in the engine
    #[test]
    fn weights_add_up_and_one_bone_counts_in_full() {
        let s = skin(vec![moved(100.0), moved(200.0)], vec![moved(10.0)], vec![]);
        let at = |bones, weights| s.now(bones, weights).map(|m| (m[0][0], m[0][3]));
        assert_eq!(at([0, NONE, NONE, NONE], [0.4, 0.0, 0.0]), Some((1.0, 100.0)));
        assert_eq!(at([0, 1, NONE, NONE], [0.25, 0.75, 0.0]), Some((1.0, 175.0)));
        // Three weights past 1 leave nothing for the fourth.
        assert_eq!(at([0, 1, NONE, 1], [0.5, 0.75, 0.0]), Some((1.25, 200.0)));
        // What belongs to a missing bone is lost.
        let (scale, x) = at([0, NONE, 1, NONE], [0.5, 0.2, 0.3]).unwrap();
        assert!((scale - 0.8).abs() < 1e-6 && (x - 110.0).abs() < 1e-4);
        assert_eq!(at([NONE, 7, NONE, NONE], [1.0, 0.0, 0.0]), None);
        assert_eq!(s.both([0, 1, NONE, NONE], [0.5, 0.5, 0.0]), Some([moved(100.0), moved(10.0)]));
    }

    // 15ECB0
    #[test]
    fn a_snapshot_names_bones_through_its_list() {
        let three = || vec![moved(0.0); 3];
        assert_eq!(skin(three(), vec![], vec![2, 1]).bones([0, 1, 2, NONE]), [2, 1, 2, NONE]);
        assert_eq!(skin(three(), vec![], vec![]).bones([0, 4, 5, NONE]), [0, 1, 2, NONE]);
    }

    #[test]
    fn a_model_at_rest_moves_nothing() {
        let bind = Transform { position: [3.0, 4.0, 5.0], rotation: [0.5, 0.5, 0.5, 0.5], scale: 2.0 };
        let m = math::after(&bind.matrix(), &bind.back().matrix());
        for (r, row) in m.iter().enumerate() {
            for (k, v) in row.iter().enumerate() {
                assert!((v - f32::from(u8::from(r == k))).abs() < 1e-5, "{m:?}");
            }
        }
    }
}
