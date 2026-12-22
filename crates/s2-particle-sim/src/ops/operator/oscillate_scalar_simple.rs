// Pushes a number of every particle up and down along one wave of the system's time.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_OscillateScalarSimple", list: List::Operators, engine: &[0x1CA3F0, 0x1CA380], notes: &[], build };

struct Oscillate {
    field: Attribute,
    rate: f32,
    frequency: f32,
    mult: f32,
    add: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute_or("m_nField", Attribute::ALPHA)?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nField = {field}") }));
    }
    Ok(Built::operator(Oscillate {
        field,
        rate: b.float_or("m_Rate", 0.0)?,
        frequency: b.float_or("m_Frequency", 1.0)?,
        mult: b.float_or("m_flOscMult", 2.0)?,
        add: b.float_or("m_flOscAdd", 0.5)?,
    }))
}

/// What the engine keeps the attribute between (`1CA380`).
fn bounds(field: Attribute) -> [f32; 2] {
    match field {
        Attribute::ALPHA | Attribute::ALPHA2 => [0.0, 1.0],
        Attribute::RADIUS | Attribute::TRAIL_LENGTH => [0.0, f32::MAX],
        _ => [f32::MIN, f32::MAX],
    }
}

impl Oscillate {
    /// What a step adds to every particle; `seconds` is the step times the strength.
    fn push(&self, time: f32, seconds: f32) -> f32 {
        math::wave(self.frequency * (self.mult * time + self.add)) * (self.rate * seconds)
    }

    /// The comparisons send what is no number to the upper bound.
    fn add_to(&self, value: f32, push: f32) -> f32 {
        let [low, high] = bounds(self.field);
        let sum = push + value;
        let sum = if sum < high { sum } else { high };
        if sum > low {
            sum
        } else {
            low
        }
    }
}

impl Operator for Oscillate {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let push = self.push(cx.time.current, strength * cx.time.dt);
        for i in 0..cx.particles.lanes() {
            let v = self.add_to(cx.particles.float(self.field, i), push);
            cx.particles.set_float(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(field: Attribute) -> Oscillate {
        Oscillate { field, rate: 4.0, frequency: 1.0, mult: 2.0, add: 0.5 }
    }

    // 1CA438 to 1CA4D0: the phase is frequency * (mult * time + add), the wave has a period of 2.
    #[test]
    fn one_wave_of_the_system_time() {
        let o = op(Attribute::RADIUS);
        assert_eq!([o.push(0.0, 0.5), o.push(0.25, 0.5), o.push(0.5, 0.5), o.push(1.0, 0.5)], [2.0, 0.0, -2.0, 2.0]);
        // A quarter into a half wave: 4 * 0.25 * 0.75.
        assert_eq!(o.push(-0.125, 0.5), 2.0 * 0.75);
    }

    // 1CA4E7: minimum with the upper bound, then maximum with the lower.
    #[test]
    fn the_value_stays_in_the_bounds_of_its_attribute() {
        assert_eq!(op(Attribute::ALPHA).add_to(0.5, 2.0), 1.0);
        assert_eq!(op(Attribute::ALPHA2).add_to(0.5, -2.0), 0.0);
        assert_eq!(op(Attribute::RADIUS).add_to(0.5, -2.0), 0.0);
        assert_eq!(op(Attribute::RADIUS).add_to(5.0, 2.0), 7.0);
        assert_eq!(op(Attribute::ROTATION).add_to(0.5, -2.0), -1.5);
        assert_eq!(op(Attribute::ALPHA).add_to(f32::NAN, 0.0), 1.0);
    }

    #[test]
    fn no_time_step_adds_nothing() {
        assert_eq!(op(Attribute::RADIUS).add_to(3.0, op(Attribute::RADIUS).push(0.3, 0.0)), 3.0);
    }
}
