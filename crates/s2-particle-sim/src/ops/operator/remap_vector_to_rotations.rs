// Turns each particle to face along a vector, then by a second one as pitch, yaw and roll.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_RemapVectorToRotations", list: List::Operators, engine: &[0x202EF0, 0x367190, 0x368870], notes: &[], build };

struct Remap {
    input: VectorValue,
    offset: VectorValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let input = b.vector_input("m_vecInput")?;
    let offset = b.vector_input("m_vecRotation")?;
    Ok(Built::operator(Remap { input, offset }))
}

/// Pitch, yaw and roll in radians for a direction and the offset, whose parts are taken as roll, pitch and yaw.
fn angles(forward: Vec3, offset: Vec3) -> Vec3 {
    // The direction keeps its length in the matrix, the other two axes come from it made 1 long.
    let (left, up) = math::basis(forward);
    let turned = math::product(math::from_axes([forward, left, up]), math::from_angles([offset[1], offset[2], offset[0]]));
    math::scale(math::angles_of_rows(&math::to_rows(turned)), f32::from_bits(0x3C8E_FA35))
}

impl Operator for Remap {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: Attribute::ROTATION.set() | Attribute::YAW.set() | Attribute::PITCH.set(), ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let mut input = self.input.reader(cx);
        let mut offset = self.offset.reader(cx);
        for i in 0..cx.particles.len() {
            let forward = input.at(cx, i);
            let [pitch, yaw, roll] = angles(forward, offset.at(cx, i));
            cx.particles.set_float(Attribute::PITCH, i, pitch);
            cx.particles.set_float(Attribute::YAW, i, yaw);
            cx.particles.set_float(Attribute::ROTATION, i, roll);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-5)
    }

    #[test]
    fn a_direction_gives_its_yaw() {
        assert!(close(angles([0.0, 1.0, 0.0], [0.0; 3]), [0.0, std::f32::consts::FRAC_PI_2, 0.0]));
    }

    // 203354 to 203388: the first part of the offset rolls.
    #[test]
    fn the_first_part_of_the_offset_is_the_roll() {
        assert!(close(angles([1.0, 0.0, 0.0], [90.0, 0.0, 0.0]), [0.0, 0.0, std::f32::consts::FRAC_PI_2]));
    }
}
