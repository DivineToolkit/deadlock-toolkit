// Adds to a value at each particle's own rate, shaped by a curve over the particle's own part of the life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RampScalarSpline",
    list: List::Operators,
    engine: &[0x1D3430, 0x144AD0, 0x1C8970, 0x1D34A0],
    notes: &[Note::Rounding("the game divides by the lifetime with the processor's approximate reciprocal")],
    build,
};

struct Ramp {
    rate: [f32; 2],
    start: [f32; 2],
    end: [f32; 2],
    bias: f32,
    field: Attribute,
    proportional: bool,
    /// Rises to the middle of the part and falls back, whatever its name says.
    mirrored: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let rate = [b.float("m_RateMin")?, b.float("m_RateMax")?];
    let start = [b.float("m_flStartTime_min")?, b.float("m_flStartTime_max")?];
    let end = [b.float("m_flEndTime_min")?, b.float("m_flEndTime_max")?];
    let bias = b.float("m_flBias")?;
    let field = b.attribute("m_nField")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nField = {field}") }));
    }
    let proportional = b.bool("m_bProportionalOp")?;
    let mirrored = b.bool("m_bEaseOut")?;
    Ok(Built::operator(Ramp { rate, start, end, bias, field, proportional, mirrored }))
}

/// A draw of 0 to 1 spread over the range.
fn spread([min, max]: [f32; 2], draw: f32) -> f32 {
    draw * (max - min) + min
}

impl Ramp {
    /// How far into its own part a particle is, 0 to 1, when it is inside it. `draws` are those of the two times.
    fn place(&self, age: f32, life: f32, draws: [f32; 2], r: Reciprocal) -> Option<f32> {
        if life <= 0.0 || life.is_nan() {
            return None;
        }
        let t = if self.proportional { age * r.of(life) } else { age };
        let (start, end) = (spread(self.start, draws[0]), spread(self.end, draws[1]));
        if !(start <= t && t < end) {
            return None;
        }
        let x = (t - start) * (1.0 / ((end - start) + f32::EPSILON));
        Some(if x.is_nan() { x } else { x.clamp(0.0, 1.0) })
    }

    /// The height of the curve at `x`.
    fn shape(&self, x: f32) -> f32 {
        let x = if self.mirrored { (if 0.5 < x { 1.0 - x } else { x }) * 2.0 } else { x };
        if self.bias <= 0.0 {
            0.0
        } else if self.bias >= 1.0 {
            1.0
        } else {
            x / ((1.0 / self.bias - 2.0) * (1.0 - x) + 1.0)
        }
    }

    /// `seconds` is the step times the strength. The comparisons send what is no number to the upper bound.
    fn add(&self, value: f32, shape: f32, draw: f32, seconds: f32) -> f32 {
        let [low, high] = match self.field {
            Attribute::ALPHA | Attribute::ALPHA2 => [0.0, 1.0],
            Attribute::RADIUS | Attribute::TRAIL_LENGTH => [0.0, f32::MAX],
            _ => [f32::MIN, f32::MAX],
        };
        let sum = value + (shape * seconds) * spread(self.rate, draw);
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
            let life = cx.particles.float(Attribute::LIFETIME, i);
            if let Some(x) = self.place(cx.age(i), life, times, cx.reciprocal) {
                let v = self.add(cx.particles.float(self.field, i), self.shape(x), rate, seconds);
                cx.particles.set_float(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(bias: f32, mirrored: bool) -> Ramp {
        Ramp { rate: [2.0, 6.0], start: [0.0, 0.5], end: [0.5, 1.0], bias, field: Attribute::RADIUS, proportional: true, mirrored }
    }

    // 1D379D to 1D37B4: from 0.25 to 0.75 of the life with draws of a half.
    #[test]
    fn each_particle_has_its_own_part_of_the_life() {
        let f = op(0.5, false);
        let at = |age, life| f.place(age, life, [0.5; 2], Reciprocal::Exact);
        assert_eq!([at(0.4, 2.0), at(1.5, 2.0), at(1.0, 0.0)], [None; 3]);
        assert!((at(1.0, 2.0).unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(at(0.5, 2.0), Some(0.0));
    }

    // 1D37EA: a part without length is no division by nothing.
    #[test]
    fn a_part_that_ends_where_it_starts_holds_nothing() {
        let mut f = op(0.5, false);
        (f.start, f.end) = ([0.5; 2], [0.5; 2]);
        assert_eq!(f.place(1.0, 2.0, [0.5; 2], Reciprocal::Exact), None);
    }

    // 1D385F to 1D3896: the bias bends the line after it was mirrored.
    #[test]
    fn the_curve_is_mirrored_before_it_is_bent() {
        assert_eq!(op(0.5, false).shape(0.25), 0.25);
        assert_eq!(op(0.25, false).shape(0.5), 0.25);
        assert_eq!([op(0.5, true).shape(0.25), op(0.5, true).shape(0.75)], [0.5, 0.5]);
        assert_eq!(op(0.25, true).shape(0.75), 0.25);
        assert_eq!([op(0.0, false).shape(0.7), op(1.0, false).shape(0.2)], [0.0, 1.0]);
    }

    // 1D3899 to 1D38BD
    #[test]
    fn the_rate_is_spread_and_the_value_kept_in_bounds() {
        let f = op(0.5, false);
        assert_eq!([f.add(1.0, 1.0, 0.5, 0.5), f.add(1.0, 0.5, 0.0, 0.5), f.add(1.0, 1.0, 0.0, -2.0)], [3.0, 1.5, 0.0]);
    }
}
