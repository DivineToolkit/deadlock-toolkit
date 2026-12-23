// Turns a control point the way another one has just moved; a still one changes nothing.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetControlPointOrientationToCPVelocity", list: List::PreEmission, engine: &[0x2872B0, 0x13C060], notes: &[], build };

struct Turn {
    input: usize,
    output: usize,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut point = |field| b.int(field).map(|n| n.clamp(0, 63) as usize);
    let (input, output) = (point("m_nCPInput")?, point("m_nCPOutput")?);
    Ok(Built::operator(Turn { input, output }))
}

/// Forward for a movement, if there is one.
fn forward(moved: Vec3) -> Option<Vec3> {
    let [x, y, z] = moved;
    let length = ((y * y + z * z) + x * x).sqrt();
    (length > 0.0).then(|| math::unit(moved))
}

impl Operator for Turn {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let moved = math::sub(cx.points.get(self.input).position, cx.points.previous(self.input).position);
        if let Some(ahead) = forward(moved) {
            let (left, up) = math::basis(ahead);
            cx.orient_point(self.output, [ahead, left, up]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 287350 to 2873F0
    #[test]
    fn the_direction_of_any_movement() {
        assert_eq!(forward([0.0, -2.0, 0.0]), Some([0.0, -1.0, 0.0]));
        assert_eq!(forward([3.0, 0.0, 4.0]), Some([0.6, 0.0, 0.8]));
        assert_eq!(forward([0.0, 0.00002, 0.0]), Some([0.0, 1.0, 0.0]));
    }

    #[test]
    fn a_huge_movement_still_has_a_direction() {
        assert_eq!(forward([0.0, 0.0, 4e18]), Some([0.0, 0.0, 1.0]));
    }

    #[test]
    fn none_when_still_or_broken() {
        assert_eq!(forward([0.0; 3]), None);
        assert_eq!(forward([f32::NAN, 1.0, 0.0]), None);
    }
}
