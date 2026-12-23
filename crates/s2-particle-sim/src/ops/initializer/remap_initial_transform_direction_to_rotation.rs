// Turns new particles by the direction a transform faces.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_RemapInitialTransformDirectionToRotation",
    list: List::Initializers,
    engine: &[0x1636C0, 0x369330, 0x366980],
    notes: &[Note::Rounding("the arctangent comes from another maths library than the game's")],
    build,
};

struct Direction {
    transform: TransformValue,
    field: Attribute,
    /// In radians.
    offset: f32,
    /// Which of pitch, yaw and roll, from behaviour version 7 on.
    component: usize,
    version: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let transform = b.transform("m_TransformInput")?;
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let offset = b.float("m_flOffsetRot")? * f32::from_bits(0x3C8E_FA35);
    let component = b.int("m_nComponent")?;
    let version = b.definition().behavior_version;
    b.expect("m_nComponent", version < 7 || (0..=2).contains(&component));
    Ok(Built::initializer(Direction { transform, field, offset, component: component.clamp(0, 2) as usize, version }))
}

impl Direction {
    /// The value from pitch, yaw and roll in degrees, or before version 7 from the direction itself.
    fn angle(&self, angles: Vec3, [x, y, _]: Vec3) -> f32 {
        if self.version >= 7 {
            return self.offset - angles[self.component] * f32::from_bits(0x3C8E_FA35);
        }
        let toward = y.atan2(x);
        let toward = if self.version < 4 { toward + std::f32::consts::PI } else { toward };
        self.offset + toward
    }
}

impl Initializer for Direction {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let rotation = self.transform.at(&cx.points, &cx.time, cx.time.current).rotation;
        let value = self.angle(math::angles_of_rows(&math::to_rows(rotation)), math::rotate(rotation, [1.0, 0.0, 0.0]));
        for i in new {
            cx.particles.set_float(self.field, i, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn angle(version: i64, component: usize, offset: f32) -> f32 {
        let d = Direction { transform: TransformValue::Identity, field: Attribute::ROTATION, offset, component, version };
        d.angle([10.0, 90.0, -30.0], [0.0, 2.0, 5.0])
    }

    // 1637B3 to 1637DC
    #[test]
    fn an_angle_of_the_transform_is_taken_off_the_offset() {
        let degrees = f32::from_bits(0x3C8E_FA35);
        assert_eq!(angle(7, 1, 1.0), 1.0 - 90.0 * degrees);
        assert_eq!(angle(12, 2, 0.0), 30.0 * degrees);
    }

    // 16388F to 1638B4
    #[test]
    fn older_systems_take_the_heading() {
        assert_eq!(angle(6, 1, 0.5), 0.5 + FRAC_PI_2);
    }

    // 1638A3
    #[test]
    fn the_oldest_look_the_other_way() {
        assert_eq!(angle(3, 0, 0.0), FRAC_PI_2 + PI);
    }
}
