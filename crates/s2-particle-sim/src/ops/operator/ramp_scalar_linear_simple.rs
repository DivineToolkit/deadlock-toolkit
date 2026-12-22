// Adds to a value at a steady rate during part of a particle's life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RampScalarLinearSimple",
    list: List::Operators,
    engine: &[0x1D3A20, 0x1D39B0],
    notes: &[Note::Rounding("the game divides by the lifetime with the processor's approximate reciprocal")],
    build,
};

struct Ramp {
    rate: f32,
    time: [f32; 2],
    field: Attribute,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let rate = b.float("m_Rate")?;
    let time = [b.float("m_flStartTime")?, b.float("m_flEndTime")?];
    let field = b.attribute("m_nField")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nField = {field}") }));
    }
    Ok(Built::operator(Ramp { rate, time, field }))
}

/// What the engine keeps the attribute between (`1D39B0`).
fn bounds(field: Attribute) -> [f32; 2] {
    match field {
        Attribute::ALPHA | Attribute::ALPHA2 => [0.0, 1.0],
        Attribute::RADIUS | Attribute::TRAIL_LENGTH => [0.0, f32::MAX],
        _ => [f32::MIN, f32::MAX],
    }
}

impl Ramp {
    fn runs(&self, age: f32, life: f32, r: Reciprocal) -> bool {
        let t = age * r.of(life);
        0.0 < life && self.time[0] <= t && t < self.time[1]
    }

    /// `seconds` is the step times the strength. The comparisons send what is no number to the upper bound.
    fn add(&self, value: f32, seconds: f32) -> f32 {
        let [low, high] = bounds(self.field);
        let sum = value + self.rate * seconds;
        let sum = if sum < high { sum } else { high };
        if sum > low {
            sum
        } else {
            low
        }
    }
}

impl Operator for Ramp {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(), writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let seconds = strength * cx.time.dt;
        for i in 0..cx.particles.lanes() {
            if self.runs(cx.age(i), cx.particles.float(Attribute::LIFETIME, i), cx.reciprocal) {
                let v = self.add(cx.particles.float(self.field, i), seconds);
                cx.particles.set_float(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(rate: f32, field: Attribute) -> Ramp {
        Ramp { rate, time: [0.25, 0.75], field }
    }

    // 1D3AE0
    #[test]
    fn runs_inside_its_part_of_the_life() {
        let f = op(1.0, Attribute::RADIUS);
        let at = |age, life| f.runs(age, life, Reciprocal::Exact);
        assert_eq!([at(0.4, 2.0), at(0.5, 2.0), at(1.0, 2.0), at(1.5, 2.0)], [false, true, true, false]);
        assert_eq!([at(0.5, 0.0), at(0.5, -1.0)], [false, false]);
    }

    // 1D3B11
    #[test]
    fn adds_the_rate_and_keeps_the_bounds() {
        assert_eq!(op(4.0, Attribute::RADIUS).add(2.0, 0.5), 4.0);
        assert_eq!(op(-10.0, Attribute::RADIUS).add(2.0, 0.5), 0.0);
        assert_eq!(op(10.0, Attribute::ALPHA).add(0.5, 0.5), 1.0);
        assert_eq!(op(-10.0, Attribute::ALPHA2).add(0.5, 0.5), 0.0);
        assert_eq!(op(-10.0, Attribute::ROTATION).add(2.0, 0.5), -3.0);
        assert_eq!(op(1.0, Attribute::ALPHA).add(f32::NAN, 0.5), 1.0);
    }
}
