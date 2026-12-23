// Keeps particles on one side of a plane.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_PlanarConstraint", list: List::Constraints, engine: &[0xEC630, 0x103460], notes: &[], build };

struct Planar {
    point: Vec3,
    normal: Vec3,
    control_point: i32,
    global_point: bool,
    global_normal: bool,
    radius_scale: FloatValue,
    /// 0 or less reaches everywhere.
    reach: FloatValue,
    old: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::constraint(Planar {
        point: b.vector("m_PointOnPlane")?,
        normal: b.vector("m_PlaneNormal")?,
        control_point: b.int("m_nControlPointNumber")?.clamp(0, 63),
        global_point: b.bool("m_bGlobalOrigin")?,
        global_normal: b.bool("m_bGlobalNormal")?,
        radius_scale: b.float_input("m_flRadiusScale")?,
        reach: b.float_input("m_flMaximumDistanceToCP")?,
        old: b.bool("m_bUseOldCode")?,
    }))
}

/// A vector along a point's axes.
fn turned(point: &ControlPoint, v: Vec3) -> Vec3 {
    std::array::from_fn(|k| (v[1] * point.left[k] + v[0] * point.forward[k]) + v[2] * point.up[k])
}

#[derive(Debug, Clone, Copy)]
struct Plane {
    origin: Vec3,
    normal: Vec3,
    /// The reach's square, when there is one.
    reach: Option<f32>,
}

impl Plane {
    /// How far a sphere is in front of the plane, and whether its centre is within reach.
    fn side(&self, p: Vec3, radius: f32) -> (f32, bool) {
        let [x, y, z] = math::sub(p, self.origin);
        let [nx, ny, nz] = self.normal;
        let square = z * z + (y * y + x * x);
        ((z * nz + y * ny + x * nx) - radius, self.reach.is_none_or(|r| square < r))
    }

    fn back(&self, p: Vec3, by: f32) -> Vec3 {
        std::array::from_fn(|k| p[k] - by * self.normal[k])
    }

    /// The old code: when one of four neighbours is behind the plane and within reach, all behind it are put back.
    fn four(&self, at: &mut [Vec3; 4], radius: [f32; 4]) -> bool {
        let sides: [(f32, bool); 4] = std::array::from_fn(|k| self.side(at[k], radius[k]));
        if !sides.iter().any(|(d, within)| *d < 0.0 && *within) {
            return false;
        }
        for (p, (d, _)) in at.iter_mut().zip(sides) {
            *p = self.back(*p, if 0.0 < d { 0.0 } else { d });
        }
        true
    }

    /// The new code with a reach puts back each one for itself; without one it goes by `four`'s sum in another order.
    fn each(&self, p: Vec3, radius: f32) -> Vec3 {
        let [x, y, z] = math::sub(p, self.origin);
        let [nx, ny, nz] = self.normal;
        let [xx, yy, zz] = [x * nx, y * ny, z * nz];
        let d = (yy + zz + xx) - radius;
        if self.reach.is_some_and(|r| r <= z * z + (y * y + x * x)) {
            return p;
        }
        self.back(p, if d < 0.0 { d } else { 0.0 })
    }
}

impl Planar {
    fn plane(&self, cx: &StepCx, reach: f32) -> Plane {
        let point = cx.points.get(self.control_point as usize);
        let normal = if self.global_normal { self.normal } else { turned(&point, self.normal) };
        let normal = if self.old {
            let [x, y, z] = normal;
            math::scale(normal, cx.reciprocal.refined_root(z * z + (y * y + x * x)))
        } else {
            math::unit(normal)
        };
        let origin = if self.global_point {
            self.point
        } else {
            // The old code takes the point between the last frame and this one at its very end.
            let mut at = point.position;
            if self.old && cx.time.dt != 0.0 {
                let before = cx.points.previous(self.control_point as usize).position;
                at = std::array::from_fn(|k| (at[k] - before[k]) + before[k]);
            }
            math::add(at, turned(&point, self.point))
        };
        Plane { origin, normal, reach: (reach > 0.0).then_some(reach * reach) }
    }
}

impl Constraint for Planar {
    type State = ();

    fn access(&self) -> Access {
        let position = Attribute::POSITION.set();
        Access { reads: position | Attribute::RADIUS.set(), writes: position, ..Access::default() }
    }

    fn enforce(&self, _: &mut (), cx: &mut StepCx) -> bool {
        let reach = self.reach.collection(cx);
        let scale = self.radius_scale.reader(cx);
        let plane = self.plane(cx, reach);
        let mut moved = false;
        for first in (0..cx.particles.lanes()).step_by(4) {
            let lanes: [usize; 4] = std::array::from_fn(|k| first + k);
            let radius = lanes.map(|i| scale.at(cx, i) * cx.particles.float(Attribute::RADIUS, i));
            let before = lanes.map(|i| cx.particles.vector(Attribute::POSITION, i));
            let mut at = before;
            if self.old {
                moved |= plane.four(&mut at, radius);
            } else {
                at = std::array::from_fn(|k| plane.each(before[k], radius[k]));
                moved |= at != before;
            }
            for (i, p) in lanes.into_iter().zip(at) {
                cx.particles.set_vector(Attribute::POSITION, i, p);
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor(reach: Option<f32>) -> Plane {
        Plane { origin: [0.0, 0.0, 1.0], normal: [0.0, 0.0, 1.0], reach }
    }

    const FOUR: [Vec3; 4] = [[0.0, 0.0, -1.0], [0.0, 0.0, 5.0], [20.0, 0.0, 0.0], [0.0, 0.0, 1.5]];

    // ECF80 to ED0B0: 1 above the plane at height 1, less the radius.
    #[test]
    fn those_behind_the_plane_come_back_to_their_radius() {
        let mut at = FOUR;
        assert!(floor(None).four(&mut at, [2.0; 4]));
        assert_eq!(at, [[0.0, 0.0, 3.0], FOUR[1], [20.0, 0.0, 3.0], [0.0, 0.0, 3.0]]);
        assert_eq!(FOUR.map(|p| floor(None).each(p, 2.0)), at);
    }

    #[test]
    fn the_old_reach_counts_for_the_four_and_the_new_one_for_each() {
        // The third is 20 away, the others less than 10.
        let mut at = FOUR;
        assert!(floor(Some(100.0)).four(&mut at, [0.0; 4]));
        assert_eq!(at[2], [20.0, 0.0, 1.0]);
        assert_eq!(floor(Some(100.0)).each(FOUR[2], 0.0), FOUR[2]);
        let mut far = [FOUR[2]; 4];
        assert!(!floor(Some(100.0)).four(&mut far, [0.0; 4]));
    }

    #[test]
    fn a_point_s_axes_turn_a_vector() {
        let point = ControlPoint { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], ..ControlPoint::default() };
        assert_eq!(turned(&point, [1.0, 2.0, 3.0]), [-2.0, 1.0, 3.0]);
    }
}
