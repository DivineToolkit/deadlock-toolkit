// Sets one number of every particle from an input.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SetFloat", list: List::Operators, engine: &[0x210D40, 0x210BD0, 0x210090], notes: &[], build };

struct SetFloat {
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
    Ok(Built::operator(SetFloat { value, lerp, field, method }))
}

impl SetFloat {
    fn bounded(&self, v: f32) -> f32 {
        let (low, high) = match self.field {
            Attribute::ALPHA | Attribute::ALPHA2 => (0.0, 1.0),
            Attribute::RADIUS | Attribute::TRAIL_LENGTH => (0.0, f32::MAX),
            _ => (-f32::MAX, f32::MAX),
        };
        let raised = if v > low { v } else { low };
        if raised < high {
            raised
        } else {
            high
        }
    }

    /// The new value; `None` for a method the engine does not have.
    fn result(&self, input: f32, lerp: f32, current: f32, initial: f32, dt: f32, strength: f32) -> Option<f32> {
        let scales = matches!(self.method, 1 | 4);
        let unit = if self.field.is_angle() && !scales { 0.017453292 } else { 1.0 };
        let lerp = math::saturate(lerp);
        // The ramp builds up over time, so the strength scales its step instead of mixing.
        if self.method == 3 {
            return Some(self.bounded(lerp * (strength * unit * dt) * input + current));
        }
        let (to, from) = match self.method {
            0 => (input * unit, current),
            1 => (input * unit * initial, initial),
            2 => (input * unit + initial, initial),
            4 => (input * unit * current, current),
            5 => (input * unit + current, current),
            _ => return None,
        };
        let out = self.bounded((to - current) * lerp + current);
        Some(if strength < 1.0 { out * strength + from * (1.0 - strength) } else { out })
    }
}

impl Operator for SetFloat {
    type State = ();

    fn access(&self) -> Access {
        let initial = if matches!(self.method, 1 | 2) { self.field.set() } else { AttributeSet::EMPTY };
        Access { writes: self.field.set(), initial, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let count = cx.particles.len();
        let lerp = self.lerp.reader(cx, 0..count);
        let value = self.value.reader(cx, 0..count);
        for i in 0..count {
            let initial = if matches!(self.method, 1 | 2) { cx.particles.initial_float(self.field, i) } else { 0.0 };
            let current = cx.particles.float(self.field, i);
            if let Some(v) = self.result(value.at(cx, i), lerp.at(cx, i), current, initial, cx.time.dt, strength) {
                cx.particles.set_float(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(field: Attribute, method: i64) -> SetFloat {
        SetFloat { value: 0.0.into(), lerp: 1.0.into(), field, method }
    }

    /// Input 3, halfway, current 10, initial 4, a quarter second.
    fn run(field: Attribute, method: i64, strength: f32) -> f32 {
        set(field, method).result(3.0, 0.5, 10.0, 4.0, 0.25, strength).unwrap_or(f32::NAN)
    }

    // 210D40
    #[test]
    fn each_method() {
        assert_eq!([0, 1, 2, 3, 4, 5].map(|m| run(Attribute::RADIUS, m, 1.0)), [6.5, 11.0, 8.5, 10.375, 20.0, 11.5]);
    }

    #[test]
    fn a_part_strength_mixes_from_what_the_method_started_with() {
        assert_eq!([0, 1, 2, 3, 4, 5].map(|m| run(Attribute::RADIUS, m, 0.5)), [8.25, 7.5, 6.25, 10.1875, 15.0, 10.75]);
    }

    #[test]
    fn each_field_has_its_bounds() {
        assert_eq!(run(Attribute::ALPHA, 0, 1.0), 1.0);
        let down = |field| set(field, 0).result(-4.0, 1.0, 0.5, 0.0, 0.0, 1.0);
        assert_eq!(
            [Attribute::ALPHA2, Attribute::RADIUS, Attribute::TRAIL_LENGTH, Attribute::SEQUENCE].map(down),
            [Some(0.0), Some(0.0), Some(0.0), Some(-4.0)]
        );
    }

    #[test]
    fn angles_are_given_in_degrees_except_when_scaling() {
        assert_eq!(set(Attribute::ROTATION, 0).result(180.0, 1.0, 0.0, 0.0, 0.0, 1.0), Some(180.0 * 0.017453292));
        assert_eq!(set(Attribute::YAW, 4).result(2.0, 1.0, 3.0, 0.0, 0.0, 1.0), Some(6.0));
    }

    #[test]
    fn the_lerp_stays_between_zero_and_one_and_an_unknown_method_does_nothing() {
        assert_eq!(set(Attribute::RADIUS, 0).result(3.0, 7.0, 10.0, 0.0, 0.0, 1.0), Some(3.0));
        assert_eq!(set(Attribute::RADIUS, 0).result(3.0, -7.0, 10.0, 0.0, 0.0, 1.0), Some(10.0));
        assert_eq!(set(Attribute::RADIUS, 6).result(3.0, 1.0, 10.0, 0.0, 0.0, 1.0), None);
    }
}
