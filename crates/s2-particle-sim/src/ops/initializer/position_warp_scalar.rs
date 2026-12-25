// Scales new particles' places in a control point's space, between two sizes by a value.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_PositionWarpScalar", list: List::Initializers, engine: &[0x147DB0, 0xC23E0, 0x3730D0], notes: &[], build };

struct WarpScalar {
    min: Vec3,
    max: Vec3,
    value: FloatValue,
    previous_scale: f32,
    /// A control point whose position multiplies both sizes.
    size_point: Option<usize>,
    point: usize,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let min = b.vector("m_vecWarpMin")?;
    let max = b.vector("m_vecWarpMax")?;
    let value = b.float_input("m_InputValue")?;
    let previous_scale = b.float("m_flPrevPosScale")?;
    let size_point = b.int("m_nScaleControlPointNumber")?;
    let size_point = (size_point >= 0).then(|| size_point.min(63) as usize);
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    Ok(Built::initializer(WarpScalar { min, max, value, previous_scale, size_point, point }))
}

/// A position counted in a control point's axes.
fn local(frame: ControlPoint, at: Vec3) -> Vec3 {
    let d = math::sub(at, frame.position);
    [frame.forward, frame.left, frame.up].map(|a| (a[1] * d[1] + a[0] * d[0]) + a[2] * d[2])
}

fn world(frame: ControlPoint, [x, y, z]: Vec3) -> Vec3 {
    std::array::from_fn(|k| (frame.forward[k] * x + frame.up[k] * z) + (frame.left[k] * y + frame.position[k]))
}

fn warped(frame: ControlPoint, at: Vec3, size: Vec3) -> Vec3 {
    world(frame, math::mul(size, local(frame, at)))
}

impl Initializer for WarpScalar {
    type State = ();

    fn access(&self) -> Access {
        // The radius too (`EA550`), which it leaves as it is.
        let writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::RADIUS.set();
        Access { reads: writes | Attribute::CREATION_TIME.set(), writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let value = self.value.reader(cx);
        let size = self.size_point.map_or([1.0; 3], |p| cx.points.get(p).position);
        let (min, max) = (math::mul(self.min, size), math::mul(self.max, size));
        for i in new {
            let t = value.at(cx, i);
            let size: Vec3 = std::array::from_fn(|k| (max[k] - min[k]) * t + min[k]);
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let frame = cx.points.born_at_frame(self.point, &cx.time, born);
            for (attribute, size) in [(Attribute::POSITION, size), (Attribute::PREVIOUS_POSITION, math::scale(size, self.previous_scale))] {
                let at = warped(frame, cx.particles.vector(attribute, i), size);
                cx.particles.set_vector(attribute, i, at);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 148042 to 148116: into the point's axes, scaled, and out again.
    #[test]
    fn a_place_is_scaled_round_the_point() {
        let flat = ControlPoint::at([10.0, 0.0, 0.0]);
        assert_eq!(warped(flat, [12.0, 1.0, 1.0], [2.0, 3.0, 4.0]), [14.0, 3.0, 4.0]);
        // Turned a quarter: the point's forward is +Y, so the x size stretches y.
        let turned = ControlPoint { position: [10.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
        assert_eq!(local(turned, [12.0, 1.0, 1.0]), [1.0, -2.0, 1.0]);
        assert_eq!(warped(turned, [12.0, 1.0, 1.0], [2.0, 3.0, 4.0]), [16.0, 2.0, 4.0]);
        assert_eq!(warped(turned, turned.position, [2.0, 3.0, 4.0]), turned.position);
    }
}
