// Turns a number of each particle towards the direction away from a control point, seen from above.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_Orient2DRelToCP", list: List::Operators, engine: &[0x1FA210], notes: &[], build };

struct Orient {
    /// Radians.
    offset: f32,
    part: f32,
    point: usize,
    field: Attribute,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let offset = b.float("m_flRotOffset")? * 0.017453292;
    let part = b.float("m_flSpinStrength")?;
    let point = b.int("m_nCP")?.clamp(0, 63) as usize;
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(Orient { offset, part, point, field }))
}

impl Orient {
    /// The value after a step, for a particle `x` and `y` away; `None` straight above or below the point.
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
        Access { reads: Attribute::POSITION.set(), writes: self.field.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let centre = cx.points.get(self.point).position;
        for i in 0..cx.particles.len() {
            let [x, y, _] = math::sub(cx.particles.vector(Attribute::POSITION, i), centre);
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
        Orient { offset, part, point: 0, field: Attribute::YAW }
    }

    // 1FA340 to 1FA3B0
    #[test]
    fn the_angle_seen_from_above_plus_half_a_circle() {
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

    // 1FA32B
    #[test]
    fn nothing_straight_above_the_point() {
        assert_eq!(orient(1.0, 0.0).turned(2.0, 0.0, 0.0, R), None);
    }
}
