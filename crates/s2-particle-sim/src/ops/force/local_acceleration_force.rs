// A constant acceleration along the axes of a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_LocalAccelerationForce", list: List::Forces, engine: &[0x11_6F10], notes: &[], build };

struct Push {
    point: i32,
    scale_point: i32,
    accel: VectorValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::force(Push { point: b.int("m_nCP")?, scale_point: b.int("m_nScaleCP")?, accel: b.vector_input("m_vecAccel")? }))
}

/// Scaled by a point's position part by part, then turned to the other point's axes.
fn turned(accel: Vec3, at: &ControlPoint, scale: Option<Vec3>) -> Vec3 {
    let v = scale.map_or(accel, |s| math::mul(accel, s));
    math::turn(&std::array::from_fn(|k| [at.forward[k], at.left[k], at.up[k]]), v)
}

impl Force for Push {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: Attribute::POSITION.set(), ..Access::default() }
    }

    // The strength is not asked, and without a point of its own the scale is left alone too.
    fn add(&self, _: &mut (), cx: &mut StepCx, _strength: f32, total: &mut [Vec3]) {
        if total.is_empty() {
            return;
        }
        let mut accel = self.accel.reader(cx).at(cx, 0);
        if let Ok(point) = usize::try_from(self.point) {
            let scale = usize::try_from(self.scale_point).ok().map(|n| cx.points.get(n).position);
            accel = turned(accel, &cx.points.get(point), scale);
        }
        total.iter_mut().for_each(|t| *t = math::add(*t, accel));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quarter() -> ControlPoint {
        ControlPoint { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], ..ControlPoint::at([5.0, 6.0, 7.0]) }
    }

    #[test]
    fn the_acceleration_lies_along_the_points_axes() {
        assert_eq!(turned([1.0, 2.0, 3.0], &ControlPoint::at([9.0; 3]), None), [1.0, 2.0, 3.0]);
        assert_eq!(turned([1.0, 2.0, 3.0], &quarter(), None), [-2.0, 1.0, 3.0]);
    }

    #[test]
    fn the_scale_is_taken_before_the_turn() {
        assert_eq!(turned([1.0, 2.0, 3.0], &quarter(), Some([10.0, 100.0, 0.0])), [-200.0, 10.0, 0.0]);
    }
}
