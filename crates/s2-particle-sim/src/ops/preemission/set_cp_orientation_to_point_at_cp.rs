// Turns a control point to look at another one.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_SetCPOrientationToPointAtCP",
    list: List::PreEmission,
    engine: &[0x28A0C0, 0x279610, 0x367190, 0x3684B0],
    notes: &[Note::Rounding("the rotation of the new axes is taken after making them unit length again")],
    build,
};

struct PointAt {
    input: usize,
    output: usize,
    /// How far the point turns from where it looks to where it should, each step.
    interpolation: FloatValue,
    flat: bool,
    avoid_singularity: bool,
    away: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let input = b.int("m_nInputCP")?.clamp(0, 63) as usize;
    let output = b.int("m_nOutputCP")?.clamp(0, 63) as usize;
    let interpolation = b.float_input("m_flInterpolation")?;
    let flat = b.bool("m_b2DOrientation")?;
    let avoid_singularity = b.bool("m_bAvoidSingularity")?;
    let away = b.bool("m_bPointAway")?;
    Ok(Built::operator(PointAt { input, output, interpolation, flat, avoid_singularity, away }))
}

/// The way from the output point to the input point, or the other way round; straight up when they are as one.
fn direction(input: Vec3, output: Vec3, flat: bool, away: bool) -> Vec3 {
    let z = if flat { output[2] } else { input[2] };
    let to = [input[0], input[1], z];
    let d = if away { math::sub(output, to) } else { math::sub(to, output) };
    let length = ((d[1] * d[1] + d[2] * d[2]) + d[0] * d[0]).sqrt();
    if length < 1e-5 {
        [0.0, 0.0, 1.0]
    } else {
        math::unit(d)
    }
}

/// The left and up axes that go with a forward one.
fn sides(forward: Vec3, avoid_singularity: bool) -> (Vec3, Vec3) {
    let [x, y, z] = forward;
    if avoid_singularity {
        // `279610`
        let start = math::unit([(1.0 - z) * (y * y) + z, 0.0, -x]);
        let dot = (start[2] * z + y * start[1]) + start[0] * x;
        let left = math::unit(math::sub(start, math::scale(forward, dot)));
        return (left, math::cross(forward, left));
    }
    // `367190`
    let length = ((z * z + y * y) + x * x).sqrt();
    let n = if length > 1e-5 { math::scale(forward, 1.0 / length) } else { forward };
    if n[0].abs() < 0.001 && n[1].abs() < 0.001 {
        return ([0.0, 1.0, 0.0], [-n[2], 0.0, 0.0]);
    }
    let nought = n[2] * 0.0;
    let left = math::unit([nought - n[1], n[0] - nought, n[1] * 0.0 - n[0] * 0.0]);
    (left, math::unit(math::cross(n, left)))
}

impl Operator for PointAt {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        if self.input == self.output {
            return;
        }
        let t = self.interpolation.collection(cx);
        let output = cx.points.get(self.output);
        let forward = direction(cx.points.get(self.input).position, output.position, self.flat, self.away);
        let (left, up) = sides(forward, self.avoid_singularity);
        let (target, _) = ControlPoint { forward, left, up, ..output }.rotation();
        let (current, _) = output.rotation();
        cx.turn_point(self.output, math::blend(current, target, t));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6), "{a:?} {b:?}");
    }

    // 28A620 to 28A72A
    #[test]
    fn the_way_between_the_points() {
        let (input, output) = ([4.0, 0.0, 3.0], [0.0; 3]);
        close(direction(input, output, false, false), [0.8, 0.0, 0.6]);
        close(direction(input, output, false, true), [-0.8, 0.0, -0.6]);
        close(direction(input, output, true, false), [1.0, 0.0, 0.0]);
        assert_eq!(direction([0.0; 3], output, false, false), [0.0, 0.0, 1.0]);
        assert_eq!(direction([0.0, 0.0, 5.0], output, true, false), [0.0, 0.0, 1.0]);
    }

    // 367190: the left axis stays level.
    #[test]
    fn a_level_left_axis() {
        let (left, up) = sides([0.0, 1.0, 0.0], false);
        close(left, [-1.0, 0.0, 0.0]);
        close(up, [0.0, 0.0, 1.0]);
        let (left, up) = sides([0.6, 0.0, 0.8], false);
        close(left, [0.0, 1.0, 0.0]);
        close(up, [-0.8, 0.0, 0.6]);
        // Straight down.
        assert_eq!(sides([0.0, 0.0, -1.0], false), ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]));
    }

    // 279610
    #[test]
    fn a_left_axis_away_from_the_pole() {
        let (left, up) = sides([1.0, 0.0, 0.0], true);
        close(left, [0.0, 0.0, -1.0]);
        close(up, [0.0, 1.0, 0.0]);
        let (left, up) = sides([0.0, 1.0, 0.0], true);
        close(left, [1.0, 0.0, 0.0]);
        close(up, [0.0, 0.0, -1.0]);
    }
}
