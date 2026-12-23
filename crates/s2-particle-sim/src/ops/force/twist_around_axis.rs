// Pushes particles around an axis through a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_TwistAroundAxis", list: List::Forces, engine: &[0x111260, 0xE7E60, 0x53CF0], notes: &[], build };

struct Twist {
    amount: f32,
    axis: Vec3,
    /// Whether the axis is on the point's own axes.
    local: bool,
    point: usize,
    /// The point whose axes turn a local axis: the first one in systems of an early behaviour version.
    turned_by: usize,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let amount = b.float("m_fForceAmount")?;
    let axis = b.vector("m_TwistAxis")?;
    let local = b.bool("m_bLocalSpace")?;
    let point = usize::try_from(b.int("m_nControlPointNumber")?).unwrap_or(0);
    let turned_by = if b.definition().behavior_version < 3 { 0 } else { point };
    Ok(Built::force(Twist { amount, axis, local, point, turned_by }))
}

/// A vector given on a point's own axes, summed as the engine sums it.
fn on_axes(p: &ControlPoint, [x, y, z]: Vec3) -> Vec3 {
    std::array::from_fn(|k| (p.left[k] * y + p.forward[k] * x) + p.up[k] * z)
}

/// The push at `d` from the centre: across both the unit axis and the way out from it. Nothing at the centre or on the
/// axis.
fn push(d: Vec3, axis: Vec3, amount: f32, reciprocal: Reciprocal) -> Vec3 {
    let square = (d[1] * d[1] + d[0] * d[0]) + d[2] * d[2];
    let r = reciprocal.refined_root(square);
    let [x, y, z] = math::scale(d, r);
    let along = (axis[2] * z + axis[1] * y) + axis[0] * x;
    let out = [x - x * along, y - y * along, z - z * along];
    let left = (out[1] * out[1] + out[0] * out[0]) + out[2] * out[2];
    if !(f32::EPSILON < square && f32::EPSILON < left) {
        return [0.0; 3];
    }
    let [x, y, z] = math::scale(out, reciprocal.refined_root(left));
    [(y * axis[2] - axis[1] * z) * amount, (axis[0] * z - x * axis[2]) * amount, (x * axis[1] - y * axis[0]) * amount]
}

impl Force for Twist {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), ..Access::default() }
    }

    fn add(&self, _: &mut (), cx: &mut StepCx, strength: f32, total: &mut [Vec3]) {
        let axis = if self.local { on_axes(&cx.points.get(self.turned_by), self.axis) } else { self.axis };
        let square = (axis[1] * axis[1] + axis[0] * axis[0]) + axis[2] * axis[2];
        let axis = math::scale(axis, cx.reciprocal.refined_root(square));
        // Between the last frame and now, at now; without a step, as it is.
        let now = cx.points.get(self.point).position;
        let centre = if cx.time.dt == 0.0 {
            now
        } else {
            let before = cx.points.previous(self.point).position;
            std::array::from_fn(|k| (now[k] - before[k]) + before[k])
        };
        let amount = strength * self.amount;
        for (i, total) in total.iter_mut().enumerate() {
            let d = math::sub(cx.particles.vector(Attribute::POSITION, i), centre);
            *total = math::add(push(d, axis, amount, cx.reciprocal), *total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Vec3 = [0.0, 0.0, 1.0];

    fn near(a: Vec3, b: Vec3) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
    }

    // 111410 to 111548: the push is the way out crossed with the axis, at the full amount at any distance.
    #[test]
    fn around_the_axis() {
        for d in [[2.0, 0.0, 0.0], [50.0, 0.0, 0.0]] {
            let f = push(d, UP, 10.0, Reciprocal::Exact);
            assert!(near(f, [0.0, -10.0, 0.0]), "{f:?}");
        }
        let f = push([0.0, 3.0, 0.0], UP, 10.0, Reciprocal::Exact);
        assert!(near(f, [10.0, 0.0, 0.0]), "{f:?}");
    }

    // 1114C9 to 1114DC
    #[test]
    fn nothing_at_the_centre_or_on_the_axis() {
        assert_eq!(push([0.0; 3], UP, 10.0, Reciprocal::Exact), [0.0; 3]);
        assert_eq!(push([0.0, 0.0, 4.0], UP, 10.0, Reciprocal::Exact), [0.0; 3]);
    }

    #[test]
    fn an_axis_without_length_pushes_nothing() {
        let axis = math::scale([0.0; 3], Reciprocal::Exact.refined_root(0.0));
        assert_eq!(push([1.0, 0.0, 0.0], axis, 10.0, Reciprocal::Exact), [0.0; 3]);
    }

    // E7E84 to E7F4A
    #[test]
    fn a_local_axis_is_on_the_points_own() {
        let p = ControlPoint { forward: [0.0, 1.0, 0.0], left: [0.0, 0.0, 1.0], up: [1.0, 0.0, 0.0], ..ControlPoint::default() };
        assert_eq!(on_axes(&p, [2.0, 3.0, 5.0]), [5.0, 2.0, 3.0]);
    }
}
