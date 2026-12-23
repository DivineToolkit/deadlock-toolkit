// Sets one number of every particle from an input that is the same for all of them.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SetFloatCollection", list: List::Operators, engine: &[0x2106B0, 0x2100F0, 0x210090], notes: &[], build };

struct Set {
    value: FloatValue,
    lerp: FloatValue,
    field: Attribute,
    method: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let value = b.float_input("m_InputValue")?;
    let lerp = b.float_input_or("m_Lerp", 1.0)?;
    let field = b.attribute("m_nOutputField")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nOutputField = {field}") }));
    }
    let method = b.choice("m_nSetMethod")?;
    Ok(Built::operator(Set { value, lerp, field, method }))
}

impl Set {
    fn bounded(&self, v: f32) -> f32 {
        let (low, high) = match self.field {
            Attribute::ALPHA | Attribute::ALPHA2 => (0.0, 1.0),
            Attribute::RADIUS | Attribute::TRAIL_LENGTH => (0.0, f32::MAX),
            _ => (-f32::MAX, f32::MAX),
        };
        let lowered = if v < high { v } else { high };
        if lowered > low {
            lowered
        } else {
            low
        }
    }

    /// The new value. `value` already has the strength, `part` is how far the way there goes.
    fn result(&self, value: f32, part: f32, current: f32, initial: f32, dt: f32) -> f32 {
        let to = match self.method {
            1 => initial * value,
            2 => initial + value,
            3 => dt * value + current,
            4 => current * value,
            5 => current + value,
            _ => value,
        };
        self.bounded((to - current) * part + current)
    }

    fn scales(&self) -> bool {
        matches!(self.method, 1 | 2)
    }
}

/// Kept between 0 and 1; what is no number stays one.
fn part(lerp: f32) -> f32 {
    let lowered = if 1.0 < lerp { 1.0 } else { lerp };
    if 0.0 > lowered {
        0.0
    } else {
        lowered
    }
}

impl Operator for Set {
    type State = ();

    fn access(&self) -> Access {
        let initial = if self.scales() { self.field.set() } else { AttributeSet::EMPTY };
        Access { writes: self.field.set(), initial, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let value = strength * self.value.collection(cx);
        let part = part(strength * self.lerp.collection(cx));
        let dt = cx.time.dt;
        let count = cx.particles.lanes();
        // Any method but 1 to 5 computes the first block of four and copies it over all the others.
        let first: [f32; 4] = if (1..=5).contains(&self.method) {
            [0.0; 4]
        } else {
            std::array::from_fn(|k| self.result(value, part, cx.particles.float(self.field, k), 0.0, dt))
        };
        for i in 0..count {
            let v = if (1..=5).contains(&self.method) {
                let initial = if self.scales() { cx.particles.initial_float(self.field, i) } else { 0.0 };
                self.result(value, part, cx.particles.float(self.field, i), initial, dt)
            } else {
                first[i % 4]
            };
            cx.particles.set_float(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(field: Attribute, method: i64) -> Set {
        Set { value: 0.0.into(), lerp: 1.0.into(), field, method }
    }

    // 2106B0: input 3, halfway, current 10, initial 4, a quarter second.
    #[test]
    fn each_method() {
        let all = [0, 1, 2, 3, 4, 5].map(|m| set(Attribute::RADIUS, m).result(3.0, 0.5, 10.0, 4.0, 0.25));
        assert_eq!(all, [6.5, 11.0, 8.5, 10.375, 20.0, 11.5]);
    }

    // 2100F0
    #[test]
    fn each_field_has_its_bounds() {
        let down = |field| set(field, 0).result(-4.0, 1.0, 0.5, 0.0, 0.0);
        let fields = [Attribute::ALPHA, Attribute::ALPHA2, Attribute::RADIUS, Attribute::TRAIL_LENGTH, Attribute::SEQUENCE];
        assert_eq!(fields.map(down), [0.0, 0.0, 0.0, 0.0, -4.0]);
        assert_eq!(set(Attribute::ALPHA, 0).result(4.0, 1.0, 0.5, 0.0, 0.0), 1.0);
    }

    // 2107C5 to 2107DA
    #[test]
    fn the_way_is_kept_between_none_and_all() {
        assert_eq!([part(-2.0), part(0.25), part(7.0)], [0.0, 0.25, 1.0]);
        assert!(part(f32::NAN).is_nan());
    }

    // No degrees for an angle, unlike the class that sets each particle.
    #[test]
    fn an_angle_is_taken_as_it_is() {
        assert_eq!(set(Attribute::ROTATION, 0).result(180.0, 1.0, 0.0, 0.0, 0.0), 180.0);
    }
}
