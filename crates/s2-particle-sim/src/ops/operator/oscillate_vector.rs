// Pushes a vector of each particle back and forth along waves, one for each part, at rates and frequencies of its own.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_OscillateVector",
    list: List::Operators,
    engine: &[0x1CA6A0, 0x1CA570],
    notes: &[Note::Rounding("the game divides by the lifetime with the processor's approximate reciprocal")],
    build,
};

/// Which of a particle's draws give the frequency and the rate of x, y and z, and the start and end of its window.
const DRAWS: [i32; 8] = [8, 12, 15, 3, 7, 9, 11, 12];

struct Oscillate {
    field: Attribute,
    rate: [Vec3; 2],
    frequency: [Vec3; 2],
    /// Takes the wave's place from the age as a part of the lifetime, not from the system's time.
    proportional: bool,
    /// Counts the window in parts of the lifetime, not in seconds.
    proportional_window: bool,
    /// Moves the previous position with the position, so the particle gains no speed.
    offset: bool,
    start: [f32; 2],
    end: [f32; 2],
    mult: FloatValue,
    add: FloatValue,
    rate_scale: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nField")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nField = {field}") }));
    }
    let mut vectors = |min: &str, max: &str| -> Result<[Vec3; 2], BuildError> { Ok([b.vector(min)?, b.vector(max)?]) };
    let rate = vectors("m_RateMin", "m_RateMax")?;
    let frequency = vectors("m_FrequencyMin", "m_FrequencyMax")?;
    let mut pair = |min: &str, max: &str| -> Result<[f32; 2], BuildError> { Ok([b.float(min)?, b.float(max)?]) };
    let start = pair("m_flStartTime_min", "m_flStartTime_max")?;
    let end = pair("m_flEndTime_min", "m_flEndTime_max")?;
    Ok(Built::operator(Oscillate {
        field,
        rate,
        frequency,
        proportional: b.bool("m_bProportional")?,
        proportional_window: b.bool("m_bProportionalOp")?,
        offset: b.bool("m_bOffset")?,
        start,
        end,
        mult: b.float_input("m_flOscMult")?,
        add: b.float_input("m_flOscAdd")?,
        rate_scale: b.float_input("m_flRateScale")?,
    }))
}

/// What the inputs give for one particle.
#[derive(Clone, Copy)]
struct Wave {
    mult: f32,
    add: f32,
    /// The step, scaled by the strength and the particle's rate scale.
    step: f32,
}

impl Oscillate {
    /// What a particle of the draws `r` (as in [`DRAWS`]) moves by. `None` outside its window.
    fn pushed(&self, wave: Wave, r: [f32; 8], [age, life]: [f32; 2], time: f32, reciprocal: Reciprocal) -> Option<Vec3> {
        let between = |min: f32, max: f32, r: f32| r * (max - min) + min;
        let part = || age * reciprocal.of(life);
        let at = if self.proportional_window { part() } else { age };
        if !(life > 0.0 && between(self.start[0], self.start[1], r[6]) <= at && at < between(self.end[0], self.end[1], r[7])) {
            return None;
        }
        Some(std::array::from_fn(|k| {
            let frequency = between(self.frequency[0][k], self.frequency[1][k], r[k]);
            let rate = between(self.rate[0][k], self.rate[1][k], r[3 + k]);
            let phase = if self.proportional { frequency * part() * wave.mult + wave.add } else { frequency * (wave.mult * time + wave.add) };
            math::wave(phase) * (rate * wave.step)
        }))
    }

    /// The value after being moved by `push`.
    fn moved(&self, value: Vec3, push: Vec3) -> Vec3 {
        let out = math::add(value, push);
        // The colours stay between 0 and 1.
        if self.field == Attribute::TINT || self.field == Attribute::GLOW {
            out.map(math::saturate)
        } else {
            out
        }
    }

    fn carries_previous(&self) -> bool {
        self.offset && self.field == Attribute::POSITION
    }
}

impl Operator for Oscillate {
    type State = ();

    fn access(&self) -> Access {
        let previous = if self.carries_previous() { Attribute::PREVIOUS_POSITION.set() } else { AttributeSet::EMPTY };
        Access {
            reads: self.field.set() | previous | Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set() | Attribute::ID.set(),
            writes: self.field.set() | previous,
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let mult = self.mult.reader(cx);
        let add = self.add.reader(cx);
        let rate_scale = self.rate_scale.reader(cx);
        let step = strength * cx.time.dt;
        let first = cx.random.seed().wrapping_add(cx.random.salt());
        for i in 0..cx.particles.lanes() {
            let wave = Wave { mult: mult.at(cx, i), add: add.at(cx, i), step: step * rate_scale.at(cx, i) };
            // Each particle's draws are found by its id, so they are the same every step.
            let id = first.wrapping_add(cx.particles.int(Attribute::ID, i));
            let r = DRAWS.map(|k| cx.random.at(id.wrapping_add(k)));
            let life = [cx.age(i), cx.particles.float(Attribute::LIFETIME, i)];
            let Some(push) = self.pushed(wave, r, life, cx.time.current, cx.reciprocal) else { continue };
            let v = self.moved(cx.particles.vector(self.field, i), push);
            cx.particles.set_vector(self.field, i, v);
            if self.carries_previous() {
                let before = math::add(cx.particles.vector(Attribute::PREVIOUS_POSITION, i), push);
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, before);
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
            rate: [[2.0, 4.0, 0.0], [6.0, 4.0, 8.0]],
            frequency: [[0.5, 1.0, 1.5], [1.5, 1.0, 1.5]],
            proportional: false,
            proportional_window: true,
            offset: true,
            start: [0.0, 0.5],
            end: [1.0, 3.0],
            mult: 2.0.into(),
            add: 0.25.into(),
            rate_scale: 1.0.into(),
        }
    }

    const WAVE: Wave = Wave { mult: 2.0, add: 0.25, step: 0.5 };
    /// Frequencies 1, 1, 1.5 and rates 3, 4, 2.
    const R: [f32; 8] = [0.5, 0.75, 0.0, 0.25, 0.5, 0.25, 0.0, 0.0];

    // 1CAF15 to 1CB0D0
    #[test]
    fn each_part_has_its_wave_and_rate() {
        // The time gives a phase of 0.5 times the frequency: waves 1, 1 and 0.75.
        let got = op(Attribute::POSITION).pushed(WAVE, R, [0.5, 2.0], 0.125, Reciprocal::Exact);
        assert_eq!(got, Some([1.5, 2.0, 0.75]));
    }

    // 1CAE36 to 1CAE6A
    #[test]
    fn a_proportional_wave_goes_by_the_part_of_the_life() {
        let mut o = op(Attribute::POSITION);
        o.proportional = true;
        // A quarter of the life: phases 0.75, 0.75 and 1.0.
        let got = o.pushed(WAVE, R, [0.5, 2.0], 100.0, Reciprocal::Exact);
        assert_eq!(got, Some([0.75 * 1.5, 0.75 * 2.0, 0.0]));
    }

    // 1CAB71 to 1CABDA
    #[test]
    fn the_window_is_drawn_and_needs_a_lifetime() {
        let mut r = R;
        (r[6], r[7]) = (0.5, 0.5);
        let at = |age, life| op(Attribute::POSITION).pushed(WAVE, r, [age, life], 0.125, Reciprocal::Exact).is_some();
        assert_eq!([0.49, 0.5, 3.9, 4.0].map(|age| at(age, 2.0)), [false, true, true, false]);
        assert!(!at(1.0, 0.0));
    }

    // 1CAFE0: the colours are held between 0 and 1, nothing else.
    #[test]
    fn only_colours_are_clamped() {
        let push = [1.0, -1.0, 0.25];
        assert_eq!(op(Attribute::TINT).moved([0.5; 3], push), [1.0, 0.0, 0.75]);
        assert_eq!(op(Attribute::POSITION).moved([0.5; 3], push), [1.5, -0.5, 0.75]);
        assert!(op(Attribute::POSITION).carries_previous() && !op(Attribute::TINT).carries_previous());
    }
}
