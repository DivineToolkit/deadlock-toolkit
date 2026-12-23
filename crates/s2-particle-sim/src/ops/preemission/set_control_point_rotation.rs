// Turns a control point about an axis of its own, a number of degrees each second.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_SetControlPointRotation",
    list: List::PreEmission,
    engine: &[0x287AF0, 0x367100, 0x365540, 0x364E20, 0x365C20, 0x3E9D0],
    notes: &[Note::Rounding("the sine and cosine of the angle are the platform's")],
    build,
};

struct Spin {
    point: usize,
    /// The point on whose axes `axis` is given.
    local: Option<usize>,
    axis: VectorValue,
    rate: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let rate = b.float_input("m_flRotRate")?;
    let axis = b.vector_input("m_vecRotAxis")?;
    let point = usize::try_from(b.int("m_nCP")?).unwrap_or(usize::MAX);
    let local = usize::try_from(b.int("m_nLocalCP")?).ok();
    Ok(Built::operator(Spin { point, local, axis, rate }))
}

/// Of unit length; a vector without one stays nothing.
fn unit([x, y, z]: Vec3) -> Vec3 {
    let length = ((z * z + y * y) + x * x).sqrt();
    if (1e-17..=1e17).contains(&length) {
        math::scale([x, y, z], 1.0 / length)
    } else if length == 0.0 {
        [0.0; 3]
    } else {
        math::unit([x, y, z])
    }
}

/// The rows of the turn by `degrees` about `axis`, which the engine takes as it is (`365540`).
fn about([x, y, z]: Vec3, degrees: f32) -> [Vec3; 3] {
    let angle = degrees * 0.017453292;
    let (s, c) = (angle.sin(), angle.cos());
    let t = 1.0 - c;
    let diagonal = |a: f32| (1.0 - a * a) * c + a * a;
    [
        [diagonal(x), (y * x) * t - s * z, (z * x) * t + s * y],
        [(y * x) * t + s * z, diagonal(y), (y * z) * t - s * x],
        [(z * x) * t - s * y, (y * z) * t + s * x, diagonal(z)],
    ]
}

/// The point's new forward, left and up: the turn inside the point's own axes, then the two side axes made unit and the
/// forward one taken across them.
fn turned(point: &ControlPoint, rows: &[Vec3; 3]) -> [Vec3; 3] {
    let column = |j: usize| -> Vec3 { std::array::from_fn(|k| (point.up[k] * rows[2][j] + point.left[k] * rows[1][j]) + point.forward[k] * rows[0][j]) };
    let (left, up) = (unit(column(1)), unit(column(2)));
    [math::cross(left, up), left, up]
}

impl Operator for Spin {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let degrees = cx.time.dt * self.rate.collection(cx);
        let mut axis = unit(self.axis.collection(cx));
        if axis == [0.0; 3] {
            axis = [0.0, 0.0, 1.0];
        }
        if let Some(local) = self.local {
            let p = cx.points.get(local);
            let rows = std::array::from_fn(|k| [p.forward[k], p.left[k], p.up[k]]);
            axis = math::turn(&rows, axis);
        }
        let axes = turned(&cx.points.get(self.point), &about(axis, degrees));
        cx.orient_point(self.point, axes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [Vec3; 3], b: [Vec3; 3]) -> bool {
        a.iter().flatten().zip(b.iter().flatten()).all(|(x, y)| (x - y).abs() < 1e-6)
    }

    // 365540, 364E20: a quarter turn about up takes forward to left.
    #[test]
    fn a_quarter_turn_about_up() {
        let axes = turned(&ControlPoint::default(), &about([0.0, 0.0, 1.0], 90.0));
        assert!(near(axes, [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]), "{axes:?}");
    }

    // 364E20: the axis is one of the point's own.
    #[test]
    fn the_turn_is_inside_the_point() {
        let rolled = ControlPoint { forward: [1.0, 0.0, 0.0], left: [0.0, 0.0, 1.0], up: [0.0, -1.0, 0.0], ..ControlPoint::default() };
        let axes = turned(&rolled, &about([0.0, 0.0, 1.0], 90.0));
        assert!(near(axes, [[0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]]), "{axes:?}");
    }

    // 288515 to 288560: the side axes lose their length, the forward one is their cross product.
    #[test]
    fn long_axes_become_unit_and_square() {
        let long = ControlPoint { forward: [5.0, 1.0, 0.0], left: [0.0, 3.0, 0.0], up: [0.0, 0.0, 2.0], ..ControlPoint::default() };
        assert_eq!(turned(&long, &about([0.0, 0.0, 1.0], 0.0)), [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    }

    #[test]
    fn no_length_is_no_direction() {
        assert_eq!(unit([0.0; 3]), [0.0; 3]);
        assert_eq!(unit([0.0, -3.0, 4.0]), [0.0, -0.6, 0.8]);
    }
}
