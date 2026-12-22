// Adds to a value at each particle's own rate, during its own part of the life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RampScalarLinear",
    list: List::Operators,
    engine: &[0x1D3030, 0x1D2F60],
    notes: &[Note::Rounding("the game divides by the lifetime with the processor's approximate reciprocal")],
    build,
};

struct Ramp {
    rate: [f32; 2],
    start: [f32; 2],
    end: [f32; 2],
    field: Attribute,
    proportional: bool,
    /// Whether the times are looked at: not for the whole life.
    timed: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let rate = [b.float("m_RateMin")?, b.float("m_RateMax")?];
    let start = [b.float("m_flStartTime_min")?, b.float("m_flStartTime_max")?];
    let end = [b.float("m_flEndTime_min")?, b.float("m_flEndTime_max")?];
    let field = b.attribute("m_nField")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nField = {field}") }));
    }
    let proportional = b.bool("m_bProportionalOp")?;
    Ok(Built::operator(Ramp::new(rate, start, end, field, proportional)))
}

/// What the engine keeps the attribute between (`1D2F60`).
fn bounds(field: Attribute) -> [f32; 2] {
    match field {
        Attribute::ALPHA | Attribute::ALPHA2 => [0.0, 1.0],
        Attribute::RADIUS | Attribute::TRAIL_LENGTH => [0.0, f32::MAX],
        _ => [f32::MIN, f32::MAX],
    }
}

/// A draw of 0 to 1 spread over the range.
fn spread([min, max]: [f32; 2], draw: f32) -> f32 {
    draw * (max - min) + min
}

impl Ramp {
    fn new(rate: [f32; 2], start: [f32; 2], end: [f32; 2], field: Attribute, proportional: bool) -> Ramp {
        let timed = start != [0.0; 2] || end != [1.0; 2] || !proportional;
        Ramp { rate, start, end, field, proportional, timed }
    }

    /// `draws` are those of the start and the end time.
    fn runs(&self, age: f32, life: f32, draws: [f32; 2], r: Reciprocal) -> bool {
        if life <= 0.0 || life.is_nan() {
            return false;
        }
        if !self.timed {
            return true;
        }
        let t = if self.proportional { age * r.of(life) } else { age };
        spread(self.start, draws[0]) <= t && t < spread(self.end, draws[1])
    }

    /// `seconds` is the step times the strength. The comparisons send what is no number to the upper bound.
    fn add(&self, value: f32, draw: f32, seconds: f32) -> f32 {
        let [low, high] = bounds(self.field);
        let sum = value + spread(self.rate, draw) * seconds;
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
        Access { reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set() | Attribute::ID.set(), writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let seconds = strength * cx.time.dt;
        // The numbers follow the particle's id, so they stay the same from step to step while the salt does.
        let base = cx.random.seed().wrapping_add(cx.random.salt());
        for i in 0..cx.particles.lanes() {
            let index = base.wrapping_add(cx.particles.int(Attribute::ID, i));
            let draw = |k: i32| cx.random.at(index.wrapping_add(k));
            let (times, rate) = ([draw(11), draw(12)], draw(0));
            if self.runs(cx.age(i), cx.particles.float(Attribute::LIFETIME, i), times, cx.reciprocal) {
                let v = self.add(cx.particles.float(self.field, i), rate, seconds);
                cx.particles.set_float(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(start: [f32; 2], end: [f32; 2], proportional: bool) -> Ramp {
        Ramp::new([2.0, 6.0], start, end, Attribute::RADIUS, proportional)
    }

    // 1D2F60
    #[test]
    fn the_whole_life_needs_no_times() {
        assert!(!op([0.0; 2], [1.0; 2], true).timed);
        assert!(op([0.0; 2], [1.0; 2], false).timed);
        assert!(op([0.0, 0.1], [1.0; 2], true).timed);
        // Without times a particle past its life still ramps; one without a life never does.
        let f = op([0.0; 2], [1.0; 2], true);
        assert_eq!([f.runs(9.0, 1.0, [0.0; 2], Reciprocal::Exact), f.runs(0.0, 0.0, [0.0; 2], Reciprocal::Exact)], [true, false]);
    }

    // 1D31D2
    #[test]
    fn each_particle_has_its_own_window() {
        let f = op([0.0, 0.5], [0.5, 1.0], true);
        let at = |age, draws| f.runs(age, 2.0, draws, Reciprocal::Exact);
        // Draws 0.5 and 0.5: from 0.25 to 0.75 of the life.
        assert_eq!([at(0.4, [0.5; 2]), at(0.5, [0.5; 2]), at(1.4, [0.5; 2]), at(1.5, [0.5; 2])], [false, true, true, false]);
        // The same in seconds.
        let s = op([0.0, 0.5], [0.5, 1.0], false);
        assert_eq!([s.runs(0.4, 2.0, [0.5; 2], Reciprocal::Exact), s.runs(0.8, 2.0, [0.5; 2], Reciprocal::Exact)], [true, false]);
    }

    // 1D332F
    #[test]
    fn the_rate_is_spread_by_its_draw() {
        let f = op([0.0; 2], [1.0; 2], true);
        assert_eq!([f.add(1.0, 0.0, 0.5), f.add(1.0, 0.5, 0.5), f.add(1.0, 0.25, 0.5)], [2.0, 3.0, 2.5]);
    }
}
