//! `CTransform`: translation and uniform scale, then a rotation.

/// A bone transform as the engine holds it: translation and scale in one vector, then the rotation quaternion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    /// Translation x, y, z.
    pub translation: [f32; 3],
    /// Uniform scale.
    pub scale: f32,
    /// Quaternion x, y, z, w.
    pub rotation: [f32; 4],
}

impl Transform {
    /// No move, no rotation, scale 1.
    pub const IDENTITY: Transform = Transform { translation: [0.0; 3], scale: 1.0, rotation: [0.0, 0.0, 0.0, 1.0] };

    /// From the stored order: translation x, y, z, scale, rotation x, y, z, w.
    pub fn from_floats(f: [f32; 8]) -> Self {
        Transform { translation: [f[0], f[1], f[2]], scale: f[3], rotation: [f[4], f[5], f[6], f[7]] }
    }

    /// The stored order: translation x, y, z, scale, rotation x, y, z, w.
    pub fn to_floats(&self) -> [f32; 8] {
        let [x, y, z] = self.translation;
        let [qx, qy, qz, qw] = self.rotation;
        [x, y, z, self.scale, qx, qy, qz, qw]
    }

    /// `self` applied after `local`: the model-space transform of a child whose parent-space transform is `local`.
    pub fn then(&self, local: &Transform) -> Transform {
        let p = rotate(self.rotation, local.translation.map(|x| x * self.scale));
        Transform {
            translation: [self.translation[0] + p[0], self.translation[1] + p[1], self.translation[2] + p[2]],
            scale: self.scale * local.scale,
            rotation: qmul(self.rotation, local.rotation),
        }
    }
}

pub(crate) fn qmul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx, aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
}

fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let t = [2.0 * (y * v[2] - z * v[1]), 2.0 * (z * v[0] - x * v[2]), 2.0 * (x * v[1] - y * v[0])];
    [v[0] + w * t[0] + (y * t[2] - z * t[1]), v[1] + w * t[1] + (z * t[0] - x * t[2]), v[2] + w * t[2] + (x * t[1] - y * t[0])]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_round_trip_in_the_stored_order() {
        let f = [1.0, 2.0, 3.0, 0.5, 0.0, 0.0, 0.70710677, 0.70710677];
        let t = Transform::from_floats(f);
        assert_eq!((t.translation, t.scale, t.rotation), ([1.0, 2.0, 3.0], 0.5, [0.0, 0.0, 0.70710677, 0.70710677]));
        assert_eq!(t.to_floats(), f);
    }

    #[test]
    fn a_child_moves_with_its_parent() {
        // A parent turned 90 degrees about z puts the child's +x offset on +y.
        let parent = Transform { translation: [10.0, 0.0, 0.0], scale: 2.0, rotation: [0.0, 0.0, 0.70710677, 0.70710677] };
        let child = Transform { translation: [1.0, 0.0, 0.0], ..Transform::IDENTITY };
        let w = parent.then(&child);
        assert!((w.translation[0] - 10.0).abs() < 1e-5 && (w.translation[1] - 2.0).abs() < 1e-5, "{w:?}");
        assert_eq!(w.scale, 2.0);
        assert_eq!(Transform::IDENTITY.then(&child), child);
    }
}
