// Adds to a value during part of a particle's life, faster in the middle of it.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RampScalarSplineSimple",
    list: List::Operators,
    engine: &[0x1D3BB0, 0x1D39B0],
    notes: &[Note::Rounding("the game divides by the lifetime with the processor's approximate reciprocal")],
    build,
};

struct Ramp {
    rate: f32,
    time: [f32; 2],
    field: Attribute,
    /// The second half of the window runs the curve back.
    ease_out: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let rate = b.float("m_Rate")?;
    let time = [b.float("m_flStartTime")?, b.float("m_flEndTime")?];
    let field = b.attribute("m_nField")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nField = {field}") }));
    }
    let ease_out = b.bool("m_bEaseOut")?;
    Ok(Built::operator(Ramp { rate, time, field, ease_out }))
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
    /// The part of the rate a particle of this age takes, inside the window.
    fn part(&self, age: f32, life: f32, r: Reciprocal) -> Option<f32> {
        let t = age * r.of(life);
        let [start, end] = self.time;
        if !(0.0 < life && start <= t && t < end) {
            return None;
        }
        let x = (t - start) * (1.0 / ((end - start) + f32::EPSILON));
        let x = if 0.0 > x { 0.0 } else { x };
        let mut x = if 1.0 < x { 1.0 } else { x };
        if self.ease_out {
            x = if 0.5 < x { 1.0 - x } else { x } * 2.0;
        }
        Some((x * -2.0 + 3.0) * (x * x))
    }

    /// `seconds` is the step times the strength.
    fn add(&self, value: f32, part: f32, seconds: f32) -> f32 {
        let [low, high] = bounds(self.field);
        let sum = part * seconds * self.rate + value;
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
            if let Some(part) = self.part(cx.age(i), cx.particles.float(Attribute::LIFETIME, i), cx.reciprocal) {
                let v = self.add(cx.particles.float(self.field, i), part, seconds);
                cx.particles.set_float(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(ease_out: bool) -> Ramp {
        Ramp { rate: 4.0, time: [0.0, 1.0], field: Attribute::RADIUS, ease_out }
    }

    // 1D3CA0: the curve of the window's share.
    #[test]
    fn follows_the_curve() {
        let part = op(false).part(0.25, 1.0, Reciprocal::Exact).unwrap();
        assert!((part - 0.15625).abs() < 1e-6);
        assert!((op(false).add(1.0, 0.5, 0.25) - 1.5).abs() < 1e-6);
    }

    #[test]
    fn easing_out_runs_it_back() {
        let at = |age| op(true).part(age, 1.0, Reciprocal::Exact).unwrap();
        assert!((at(0.25) - 0.5).abs() < 1e-6);
        assert!((at(0.75) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn outside_the_window_and_the_bounds() {
        assert_eq!(op(false).part(1.0, 1.0, Reciprocal::Exact), None);
        assert_eq!(op(false).part(0.5, 0.0, Reciprocal::Exact), None);
        assert_eq!(op(false).add(1.0, 1.0, -1.0), 0.0);
    }
}
