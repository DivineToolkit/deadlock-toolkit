// Turns the distance between two transforms into a number of each particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_DistanceBetweenTransforms", list: List::Operators, engine: &[0x1E63B0, 0x1E6130], notes: &[], build };

struct Between {
    field: Attribute,
    start: TransformValue,
    end: TransformValue,
    /// Distance at the start and the end, then the values for them.
    remap: [FloatValue; 4],
    method: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute_or("m_nFieldOutput", Attribute::RADIUS)?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let start = b.transform("m_TransformStart")?;
    let end = b.transform("m_TransformEnd")?;
    let remap = [b.float_input("m_flInputMin")?, b.float_input("m_flInputMax")?, b.float_input("m_flOutputMin")?, b.float_input("m_flOutputMax")?];
    let method = b.choice("m_nSetMethod")?;
    // The line of sight asks the world, which is not there.
    b.expect_false("m_bLOS")?;
    b.ignore(&["m_CollisionGroupName", "m_nTraceSet", "m_flMaxTraceLength", "m_flLOSScale"]);
    Ok(Built::operator(Between { field, start, end, remap, method }))
}

impl Between {
    /// The new value for a distance, the two distances and values of the remap and what the particle has.
    fn result(&self, distance: f32, [near, far, low, high]: [f32; 4], current: f32, initial: f32, strength: f32, dt: f32) -> f32 {
        let span = if far == near { 1.0 } else { far - near };
        let part = (distance - near) / span;
        // A broken number stays one.
        let part = if part > 1.0 {
            1.0
        } else if part < 0.0 {
            0.0
        } else {
            part
        };
        let value = (high - low) * part + low;
        let value = match self.method {
            1 => value * initial,
            2 => value + initial,
            3 => value * dt + current,
            4 => value * current,
            5 => value + current,
            _ => value,
        };
        (value - current) * strength + current
    }
}

impl Operator for Between {
    type State = ();

    fn access(&self) -> Access {
        let field = self.field.set();
        let initial = if matches!(self.method, 1 | 2) { field } else { AttributeSet::EMPTY };
        Access { writes: field, initial, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let [from, to] = [&self.start, &self.end].map(|t| t.at(&cx.points, &cx.time, cx.time.current).position);
        let [x, y, z] = math::sub(from, to);
        let distance = ((z * z + y * y) + x * x).sqrt();
        let mut remap = self.remap.each_ref().map(|v| v.reader(cx));
        for i in 0..cx.particles.lanes() {
            let values = remap.each_mut().map(|v| v.at(cx, i));
            let current = cx.particles.float(self.field, i);
            let initial = if matches!(self.method, 1 | 2) { cx.particles.initial_float(self.field, i) } else { 0.0 };
            cx.particles.set_float(self.field, i, self.result(distance, values, current, initial, strength, cx.time.dt));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(method: i64) -> Between {
        let none = || TransformValue::Identity;
        let remap = [0.0.into(), 0.0.into(), 0.0.into(), 0.0.into()];
        Between { field: Attribute::RADIUS, start: none(), end: none(), remap, method }
    }

    /// Distances of 1 to 3 give 10 to 90.
    const REMAP: [f32; 4] = [1.0, 3.0, 10.0, 90.0];

    // 1E6CD0 to 1E6D15
    #[test]
    fn remaps_between_the_distances() {
        let at = |d| op(0).result(d, REMAP, 2.0, 3.0, 1.0, 0.1);
        assert_eq!([at(0.0), at(1.0), at(2.0), at(2.5), at(9.0)], [10.0, 10.0, 50.0, 70.0, 90.0]);
        assert_eq!(op(0).result(1.5, [1.0, 1.0, 10.0, 90.0], 2.0, 3.0, 1.0, 0.1), 50.0);
        assert!(at(f32::NAN).is_nan());
    }

    // 1E6D2B to 1E6D48
    #[test]
    fn each_method() {
        let all = [0, 1, 2, 3, 4, 5].map(|m| op(m).result(2.0, REMAP, 2.0, 3.0, 1.0, 0.5));
        assert_eq!(all, [50.0, 150.0, 53.0, 27.0, 100.0, 52.0]);
    }

    // 1E6D4B to 1E6D54
    #[test]
    fn the_strength_takes_part_of_the_way() {
        assert_eq!(op(0).result(2.0, REMAP, 2.0, 3.0, 0.25, 0.1), 14.0);
        assert_eq!(op(5).result(2.0, REMAP, 2.0, 3.0, 0.0, 0.1), 2.0);
    }
}
