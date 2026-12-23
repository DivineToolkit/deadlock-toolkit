// Turns a control point the way another one has just moved.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SetCPOrientationToDirection", list: List::Operators, engine: &[0x200F80], notes: &[], build };

struct Turn {
    input: usize,
    output: usize,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut point = |field| b.int(field).map(|n| n.clamp(0, 63) as usize);
    let (input, output) = (point("m_nInputControlPoint")?, point("m_nOutputControlPoint")?);
    Ok(Built::operator(Turn { input, output }))
}

/// Forward for a movement: along +X when there is next to none.
fn forward(moved: Vec3) -> Vec3 {
    let [x, y, z] = moved;
    let length = ((y * y + z * z) + x * x).sqrt();
    if length < 0.001 || length > 9.9999998e16 {
        [1.0, 0.0, 0.0]
    } else {
        math::unit(moved)
    }
}

impl Operator for Turn {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let ahead = forward(math::sub(cx.points.get(self.input).position, cx.points.previous(self.input).position));
        let (left, up) = math::basis(ahead);
        cx.orient_point(self.output, [ahead, left, up]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 201040 to 2010E0
    #[test]
    fn the_direction_of_the_movement() {
        assert_eq!(forward([0.0, 0.0, 2.0]), [0.0, 0.0, 1.0]);
        assert_eq!(forward([3.0, -4.0, 0.0]), [0.6, -0.8, 0.0]);
    }

    #[test]
    fn along_x_when_it_hardly_moved() {
        assert_eq!(forward([0.0; 3]), [1.0, 0.0, 0.0]);
        assert_eq!(forward([0.0, 0.0009, 0.0]), [1.0, 0.0, 0.0]);
        assert_eq!(forward([0.0, 0.002, 0.0]), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn a_broken_position_stays_broken() {
        assert!(forward([f32::NAN, 0.0, 0.0])[0].is_nan());
        assert_eq!(forward([f32::INFINITY, 0.0, 0.0]), [1.0, 0.0, 0.0]);
    }
}
