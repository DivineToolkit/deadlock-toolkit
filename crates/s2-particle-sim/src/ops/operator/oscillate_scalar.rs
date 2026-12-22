// Pushes a number of each particle up and down along a wave, at a rate and frequency of its own.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_OscillateScalar",
    list: List::Operators,
    engine: &[0x1C9E20],
    notes: &[Note::Rounding("the game divides by the lifetime with the processor's approximate reciprocal")],
    build,
};

struct Oscillate {
    field: Attribute,
    rate: [f32; 2],
    frequency: [f32; 2],
    /// Takes the wave's place from the age as a part of the lifetime, not from the system's time.
    proportional: bool,
    /// Counts the window in parts of the lifetime, not in seconds.
    proportional_window: bool,
    start: [f32; 2],
    end: [f32; 2],
    mult: f32,
    add: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nField")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nField = {field}") }));
    }
    let mut pair = |min: &str, max: &str| -> Result<[f32; 2], BuildError> { Ok([b.float(min)?, b.float(max)?]) };
    let rate = pair("m_RateMin", "m_RateMax")?;
    let frequency = pair("m_FrequencyMin", "m_FrequencyMax")?;
    let start = pair("m_flStartTime_min", "m_flStartTime_max")?;
    let end = pair("m_flEndTime_min", "m_flEndTime_max")?;
    Ok(Built::operator(Oscillate {
        field,
        rate,
        frequency,
        proportional: b.bool("m_bProportional")?,
        proportional_window: b.bool("m_bProportionalOp")?,
        start,
        end,
        mult: b.float("m_flOscMult")?,
        add: b.float("m_flOscAdd")?,
    }))
}

fn between([min, max]: [f32; 2], r: f32) -> f32 {
    r * (max - min) + min
}

impl Oscillate {
    /// The value after a step, for a particle of the draws `r`: frequency, rate, start and end. `None` outside its window.
    fn moved(&self, value: f32, r: [f32; 4], [age, life]: [f32; 2], [time, step]: [f32; 2], reciprocal: Reciprocal) -> Option<f32> {
        let part = || age * reciprocal.of(life);
        let at = if self.proportional_window { part() } else { age };
        if !(life > 0.0 && between(self.start, r[2]) <= at && at < between(self.end, r[3])) {
            return None;
        }
        let frequency = between(self.frequency, r[0]);
        let phase = if self.proportional { frequency * part() * self.mult + self.add } else { frequency * (self.mult * time + self.add) };
        let out = math::wave(phase) * (between(self.rate, r[1]) * step) + value;
        // The two alphas stay between 0 and 1.
        let alpha = self.field == Attribute::ALPHA || self.field == Attribute::ALPHA2;
        Some(if alpha { math::saturate(out) } else { out })
    }
}

impl Operator for Oscillate {
    type State = ();

    fn access(&self) -> Access {
        Access {
            reads: self.field.set() | Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set() | Attribute::ID.set(),
            writes: self.field.set(),
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let step = strength * cx.time.dt;
        let first = cx.random.seed().wrapping_add(cx.random.salt());
        for i in 0..cx.particles.lanes() {
            // Each particle's draws are found by its id, so they are the same every step.
            let id = first.wrapping_add(cx.particles.int(Attribute::ID, i));
            let r = [0, 1, 11, 12].map(|k| cx.random.at(id.wrapping_add(k)));
            let value = cx.particles.float(self.field, i);
            let (age, life) = (cx.age(i), cx.particles.float(Attribute::LIFETIME, i));
            if let Some(v) = self.moved(value, r, [age, life], [cx.time.current, step], cx.reciprocal) {
                cx.particles.set_float(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(field: Attribute) -> Oscillate {
        Oscillate {
            field,
            rate: [2.0, 6.0],
            frequency: [0.5, 1.5],
            proportional: false,
            proportional_window: true,
            start: [0.0, 0.5],
            end: [1.0, 3.0],
            mult: 2.0,
            add: 0.25,
        }
    }

    fn moved(o: &Oscillate, value: f32, r: [f32; 4], age: f32, time: f32) -> Option<f32> {
        o.moved(value, r, [age, 2.0], [time, 0.5], Reciprocal::Exact)
    }

    // 1CA213
    #[test]
    fn the_wave_is_two_parabolas() {
        assert_eq!([0.0, 0.25, 0.5, 1.0, 1.5, 2.0, 2.5].map(math::wave), [0.0, 0.75, 1.0, 0.0, -1.0, 0.0, 1.0]);
        assert_eq!([-0.5, -1.5, -2.25].map(math::wave), [-1.0, 1.0, -0.75]);
    }

    // 1CA1FA to 1CA2A6
    #[test]
    fn the_wave_goes_by_the_time_or_by_the_part_of_the_life() {
        let r = [0.5, 0.25, 0.0, 0.0];
        // Frequency 1, rate 3: at time 0.125 the phase is 2 * 0.125 + 0.25 = 0.5.
        assert_eq!(moved(&op(Attribute::RADIUS), 10.0, r, 0.5, 0.125), Some(10.0 + 1.5));
        let mut o = op(Attribute::RADIUS);
        o.proportional = true;
        // A quarter of the life: 1 * 0.25 * 2 + 0.25 = 0.75, where the wave is 0.75.
        assert_eq!(moved(&o, 10.0, r, 0.5, 100.0), Some(10.0 + 0.75 * 1.5));
    }

    // 1CA0F0 to 1CA111
    #[test]
    fn the_window_is_drawn_between_the_start_and_the_end_times() {
        let mut o = op(Attribute::RADIUS);
        // Start 0.25 and end 2 of a life of 2, so ages 0.5 to 4.
        let r = [0.5, 0.25, 0.5, 0.5];
        let at = |o: &Oscillate, age| moved(o, 0.0, r, age, 0.125).is_some();
        assert_eq!([0.49, 0.5, 3.9, 4.0].map(|age| at(&o, age)), [false, true, true, false]);
        o.proportional_window = false;
        assert_eq!([0.2, 0.25, 1.9, 2.0].map(|age| at(&o, age)), [false, true, true, false]);
        assert_eq!(o.moved(0.0, r, [1.0, 0.0], [0.125, 0.5], Reciprocal::Exact), None);
    }

    // 1CA2A9
    #[test]
    fn only_the_alphas_are_held_between_0_and_1() {
        let r = [0.5, 0.25, 0.0, 0.0];
        for (field, want) in [(Attribute::ALPHA, 1.0), (Attribute::ALPHA2, 1.0), (Attribute::RADIUS, 2.0)] {
            assert_eq!(moved(&op(field), 0.5, r, 0.5, 0.125), Some(want), "{field}");
        }
    }
}
