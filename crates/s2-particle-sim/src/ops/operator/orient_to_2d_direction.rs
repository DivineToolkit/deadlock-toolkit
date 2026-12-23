// Turns a number of each particle towards a direction, seen from above.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_OrientTo2dDirection",
    list: List::Operators,
    engine: &[0x1F98A0],
    notes: &[Note::Rounding("the arctangent comes from another maths library than the game's")],
    build,
};

struct Orient {
    direction: VectorValue,
    /// Radians.
    offset: f32,
    part: f32,
    field: Attribute,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let direction = b.vector_input("m_vecInput")?;
    let offset = b.float_or("m_flRotOffset", 0.0)? * 0.017453292;
    let part = b.float_or("m_flSpinStrength", 1.0)?;
    let field = b.attribute_or("m_nFieldOutput", Attribute::YAW)?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(Orient { direction, offset, part, field }))
}

impl Orient {
    /// The value after a step; `None` for a direction straight up, straight down or none.
    fn turned(&self, value: f32, x: f32, y: f32, r: Reciprocal) -> Option<f32> {
        if x == 0.0 && y == 0.0 {
            return None;
        }
        let square = (x * x + f32::EPSILON) + y * y;
        let root = r.root(square);
        let per = (3.0 - (root * square) * root) * (root * 0.5);
        let at = ((y * per).atan2(x * per) + std::f32::consts::PI) + self.offset;
        Some((at - value) * self.part + value)
    }
}

impl Operator for Orient {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set() | self.field.set(), writes: self.field.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let mut direction = self.direction.reader(cx);
        for i in 0..cx.particles.len() {
            let [x, y, _] = direction.at(cx, i);
            if let Some(v) = self.turned(cx.particles.float(self.field, i), x, y, cx.reciprocal) {
                cx.particles.set_float(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Reciprocal = Reciprocal::Exact;
    const PI: f32 = std::f32::consts::PI;

    fn orient(part: f32, offset: f32) -> Orient {
        Orient { direction: [0.0; 3].into(), offset, part, field: Attribute::YAW }
    }

    // 1F9CA1 to 1F9D13
    #[test]
    fn the_angle_of_the_direction_plus_half_a_circle() {
        let o = orient(1.0, 0.0);
        let at = |x, y| o.turned(0.0, x, y, R).unwrap();
        assert!((at(3.0, 0.0) - PI).abs() < 1e-6 && (at(0.0, 3.0) - 1.5 * PI).abs() < 1e-6);
        assert!((at(-2.0, 0.0) - 2.0 * PI).abs() < 1e-6 && (at(0.0, -2.0) - 0.5 * PI).abs() < 1e-6);
    }

    #[test]
    fn a_part_of_the_way_from_the_value() {
        let v = orient(0.25, 1.0).turned(2.0, 5.0, 0.0, R).unwrap();
        assert!((v - ((PI + 1.0 - 2.0) * 0.25 + 2.0)).abs() < 1e-6);
    }

    // 1F9C8F
    #[test]
    fn nothing_without_a_direction() {
        assert_eq!(orient(1.0, 0.0).turned(2.0, 0.0, 0.0, R), None);
    }
}
