// Turns where a control point is on the screen into an angle about its middle and a direction.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_ControlPointToRadialScreenSpace", list: List::PreEmission, engine: &[0x28FA30, 0x28F910, 0x369110, 0x279700], notes: &[], build };

struct Radial {
    point: usize,
    angle: (usize, usize),
    direction: usize,
}

struct Nothing;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut point = |field| Ok::<_, BuildError>(b.int(field)?.clamp(0, 63) as usize);
    let [point, angle, direction] = [point("m_nCPIn")?, point("m_nCPOut")?, point("m_nCPSSPosOut")?];
    b.ignore(&["m_vecCP1Pos"]);
    // Below 0 none of it runs.
    Ok(match usize::try_from(b.int("m_nCPOutField")?) {
        Ok(component) => Built::operator(Radial { point, angle: (angle, component), direction }),
        Err(_) => Built::operator(Nothing),
    })
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    (a[1] * b[1] + a[2] * b[2]) + a[0] * b[0]
}

/// The angle, from the left of the view towards its top, and the direction that belongs to it.
fn seen(at: Vec3, eye: Vec3, [forward, left, up]: [Vec3; 3]) -> (f32, Vec3) {
    let forward = math::unit(forward);
    let toward = dot(math::unit(math::sub(at, eye)), forward);
    let flat = math::sub(at, math::scale(forward, dot(forward, at) - dot(forward, eye)));
    let [a, b] = [left, up].map(|side| dot(flat, side) - dot(side, eye));
    let length = (a * a + b * b).sqrt();
    let [a, b] = if length == 0.0 { [0.0; 2] } else { [a, b].map(|v| (1.0 / length) * v) };
    (b.atan2(a), [a * 10.0, b * 10.0, toward])
}

impl Operator for Radial {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let view = cx.view();
        let (angle, direction) = seen(cx.points.get(self.point).position, view.eye, math::to_axes(view.rotation));
        cx.place_point_component(self.angle.0, self.angle.1, |_| angle);
        cx.place_point(self.direction, direction);
    }
}

impl Operator for Nothing {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), _: &mut StepCx, _: f32) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    // Played: 28FA30
    #[test]
    fn what_is_left_and_above_has_an_angle_between_them() {
        let axes = math::to_axes(math::IDENTITY);
        let (angle, d) = seen([100.0, 30.0, 10.0], [0.0; 3], axes);
        assert!((angle - 0.321_750_6).abs() < 1e-6);
        assert!((d[0] - 9.486_834).abs() < 1e-5 && (d[1] - 3.162_278).abs() < 1e-5 && (d[2] - 0.953_462_6).abs() < 1e-6, "{d:?}");
        assert_eq!(seen([50.0, 0.0, 0.0], [0.0; 3], axes), (0.0, [0.0, 0.0, 1.0]));
        assert_eq!(seen([1.0; 3], [1.0; 3], axes), (0.0, [0.0; 3]));
    }
}
