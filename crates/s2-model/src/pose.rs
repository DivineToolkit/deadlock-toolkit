//! The skeleton's bind pose in model space.

use crate::error::{Error, Result};
use crate::model::Model;

/// A bone's transform in model space: rotate and scale, then move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BonePose {
    /// Translation.
    pub position: [f32; 3],
    /// Quaternion x, y, z, w.
    pub rotation: [f32; 4],
    /// Uniform scale.
    pub scale: f32,
}

impl BonePose {
    /// No move, no rotation, scale 1.
    pub const IDENTITY: BonePose = BonePose { position: [0.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], scale: 1.0 };

    /// `self` applied after `local`: the world pose of a child whose parent-relative pose is `local`.
    pub fn then(&self, local: &BonePose) -> BonePose {
        let p = rotate(self.rotation, local.position.map(|x| x * self.scale));
        BonePose {
            position: [self.position[0] + p[0], self.position[1] + p[1], self.position[2] + p[2]],
            rotation: qmul(self.rotation, local.rotation),
            scale: self.scale * local.scale,
        }
    }

    /// Row-major 3x4, the layout of `MDAT` `m_invBindPose`.
    pub fn matrix(&self) -> [f32; 12] {
        let [x, y, z, w] = self.rotation;
        let s = self.scale;
        let r = [
            [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
            [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
            [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
        ];
        let mut m = [0.0; 12];
        for i in 0..3 {
            for j in 0..3 {
                m[4 * i + j] = r[i][j] * s;
            }
            m[4 * i + 3] = self.position[i];
        }
        m
    }
}

fn qmul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
}

fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let t = [2.0 * (y * v[2] - z * v[1]), 2.0 * (z * v[0] - x * v[2]), 2.0 * (x * v[1] - y * v[0])];
    [v[0] + w * t[0] + (y * t[2] - z * t[1]), v[1] + w * t[1] + (z * t[0] - x * t[2]), v[2] + w * t[2] + (x * t[1] - y * t[0])]
}

// Unit length; a zero quaternion becomes no rotation, as in the engine.
fn unit(q: [f32; 4]) -> [f32; 4] {
    let len = q.iter().map(|x| x * x).sum::<f32>().sqrt();
    if len == 0.0 {
        return BonePose::IDENTITY.rotation;
    }
    q.map(|x| x / len)
}

impl Model<'_> {
    /// Every bone's model-space bind pose as `meshsystem.dll` composes it (`sub_18003A330`, `sub_180030A70`): the
    /// parent-relative poses of `m_modelSkeleton` chained from the root, a parent's scale multiplying its children's
    /// offsets and scales (`m_boneScaleParent`), each composed rotation made unit length. A parent past the skeleton
    /// or a loop is an error.
    pub fn bind_pose(&self) -> Result<Vec<BonePose>> {
        let bones = self.skeleton()?;
        let mut out: Vec<Option<BonePose>> = vec![None; bones.len()];
        for start in 0..bones.len() {
            let mut chain = Vec::new();
            let mut at = start;
            // Walk up to a bone already placed or a root; a walk longer than the skeleton is a loop.
            let base = loop {
                if let Some(p) = out[at] {
                    break p;
                }
                if chain.len() > bones.len() {
                    return Err(Error::Field {
                        index: self.data.index,
                        path: format!("m_modelSkeleton.m_nParent[{start}]"),
                        want: "a parent chain without a loop",
                    });
                }
                chain.push(at);
                match bones[at].parent {
                    -1 => break BonePose::IDENTITY,
                    p => match usize::try_from(p).ok().filter(|&p| p < bones.len()) {
                        Some(p) => at = p,
                        None => return Err(Error::Field { index: self.data.index, path: format!("m_modelSkeleton.m_nParent[{at}]"), want: "a bone or -1" }),
                    },
                }
            };
            let mut pose = base;
            for &b in chain.iter().rev() {
                let bone = &bones[b];
                pose = pose.then(&BonePose { position: bone.position, rotation: bone.rotation, scale: bone.scale });
                pose.rotation = unit(pose.rotation);
                out[b] = Some(pose);
            }
        }
        Ok(out.into_iter().map(|p| p.unwrap_or(BonePose::IDENTITY)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: &[f32], b: &[f32]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5 * y.abs().max(1.0))
    }

    #[test]
    fn poses_chain_rotation_then_offset() {
        // A quarter turn about z, then a child one unit along x lands on y.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let parent = BonePose { position: [0.0, 0.0, 10.0], rotation: [0.0, 0.0, h, h], scale: 1.0 };
        let child = parent.then(&BonePose { position: [1.0, 0.0, 0.0], ..BonePose::IDENTITY });
        assert!(close(&child.position, &[0.0, 1.0, 10.0]), "{child:?}");
        let m = child.matrix();
        assert!(close(&m, &[0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 10.0]), "{m:?}");
        let s = BonePose { scale: 2.0, ..BonePose::IDENTITY }.then(&BonePose { position: [1.0, 0.0, 0.0], ..BonePose::IDENTITY });
        assert_eq!(s.position, [2.0, 0.0, 0.0]);
    }

    #[test]
    fn bind_pose_scales_children_by_their_parents() {
        let f = crate::testutil::two_meshes(s2_kv3::Version::V5);
        let mut m = Model::parse(&f).unwrap();
        let d = m.data.doc_mut();
        let mut set = |at: &str, v: f64| d.set_number(&format!("m_modelSkeleton.{at}").parse().unwrap(), s2_kv3::Number::Double(v)).unwrap();
        // Root at (1, 2, 3), a quarter turn about x (z goes to -y), scale 2; head 60 along z, a quarter turn about z, scale 1.5.
        let h = std::f64::consts::FRAC_1_SQRT_2;
        for (k, v) in [1.0, 2.0, 3.0].into_iter().enumerate() {
            set(&format!("m_bonePosParent[0][{k}]"), v);
        }
        set("m_boneRotParent[0][0]", h);
        set("m_boneRotParent[0][3]", h);
        set("m_boneRotParent[1][2]", h);
        set("m_boneRotParent[1][3]", h);
        set("m_boneScaleParent[0]", 2.0);
        set("m_boneScaleParent[1]", 1.5);
        let p = m.bind_pose().unwrap();
        assert_eq!((p[0].position, p[0].scale), ([1.0, 2.0, 3.0], 2.0));
        // (1, 2, 3) + 2 * (0, -60, 0) and 2 * 1.5; without the parent's scale it would be (1, -58, 3).
        assert!(close(&p[1].position, &[1.0, -118.0, 3.0]) && p[1].scale == 3.0, "{:?}", p[1]);
        // The head's own turn comes first: its x goes to y, then the root's turn takes that to z. The other order leaves it on y.
        assert!(close(&p[1].rotation, &[0.5, -0.5, 0.5, 0.5]), "{:?}", p[1]);
        // A grandchild takes the product: (1, -118, 3) + 3 * (0, 0, 10).
        let hand = p[1].then(&BonePose { position: [10.0, 0.0, 0.0], scale: 0.5, ..BonePose::IDENTITY });
        assert!(close(&hand.position, &[1.0, -118.0, 33.0]) && hand.scale == 1.5, "{hand:?}");
    }

    #[test]
    fn bind_pose_normalizes_each_rotation() {
        let f = crate::testutil::two_meshes(s2_kv3::Version::V5);
        let mut m = Model::parse(&f).unwrap();
        let d = m.data.doc_mut();
        let mut set = |at: &str, v: f64| d.set_number(&format!("m_modelSkeleton.{at}").parse().unwrap(), s2_kv3::Number::Double(v)).unwrap();
        // A quarter turn about x stored at length 2, and a child whose rotation is all zero.
        set("m_boneRotParent[0][0]", std::f64::consts::SQRT_2);
        set("m_boneRotParent[0][3]", std::f64::consts::SQRT_2);
        set("m_boneRotParent[1][3]", 0.0);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let p = m.bind_pose().unwrap();
        assert!(close(&p[0].rotation, &[h, 0.0, 0.0, h]), "{:?}", p[0]);
        assert!(close(&p[1].position, &[0.0, -60.0, 0.0]), "{:?}", p[1]);
        assert_eq!(p[1].rotation, [0.0, 0.0, 0.0, 1.0]);
    }
}
