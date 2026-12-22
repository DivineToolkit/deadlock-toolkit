// Fades alpha to zero over the last part of a particle's life, for a time each particle may draw for itself.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_FadeOut",
    list: List::Operators,
    engine: &[0x1C90C0, 0x1C90B0, 0x2684F0, 0x268670, 0x268820, 0x2689B0, 0x268B70, 0x268E30, 0x269120, 0x2693F0],
    notes: &[Note::Rounding("the game divides by the fade time and the lifetime with the processor's approximate reciprocal")],
    build,
};

struct FadeOut {
    time: [f32; 2],
    /// The exponent of the draw in quarters, when the two times differ.
    random: Option<i32>,
    proportional: bool,
    ease: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let (min, max) = (b.float("m_flFadeOutTimeMin")?, b.float("m_flFadeOutTimeMax")?);
    let exponent = b.float("m_flFadeOutTimeExp")?;
    let (proportional, ease) = (b.bool("m_bProportional")?, b.bool("m_bEaseInAndOut")?);
    // The engine takes the bias into account only when it is 0.5, where it changes nothing.
    b.ignore(&["m_flFadeBias"]);
    Ok(Built::operator(FadeOut::new([min, max], exponent, proportional, ease)))
}

impl FadeOut {
    // `1C90C0`
    fn new([min, max]: [f32; 2], exponent: f32, proportional: bool, ease: bool) -> FadeOut {
        let random = (min != max).then(|| truncate(exponent.clamp(-255.0, 255.0) * 4.0));
        // A range that starts at 0 becomes the smallest step, at both ends.
        let time = if random.is_some() && min == 0.0 { [f32::EPSILON; 2] } else { [min, max] };
        FadeOut { time, random, proportional, ease }
    }

    /// The fade time of a particle whose draw is `r`.
    fn time(&self, r: f32, reciprocal: Reciprocal) -> f32 {
        let [min, max] = self.time;
        match self.random {
            Some(quarters) => quarter_power(r, quarters, reciprocal) * (max - min) + min,
            None => min,
        }
    }

    /// How far into the fade `age` is; `None` before it starts.
    fn at(&self, age: f32, life: f32, time: f32, r: Reciprocal) -> Option<f32> {
        let (now, end) = if self.proportional { (age * r.of(life), 1.0) } else { (age, life) };
        let start = end - time;
        (start < now).then(|| math::saturate(r.of(end - start) * (now - start)))
    }

    /// The alpha at `x` of the fade of a particle born with `initial`.
    fn alpha(&self, x: f32, initial: f32) -> f32 {
        if self.ease {
            (-initial * ((x * -2.0 + 3.0) * (x * x)) + initial).max(0.0)
        } else {
            (1.0 - x) * initial
        }
    }
}

/// `v` to the power of a whole number of quarters (`374410`).
pub(super) fn quarter_power(v: f32, quarters: i32, reciprocal: Reciprocal) -> f32 {
    let n = quarters.unsigned_abs();
    let root = v.sqrt();
    let mut out = if n & 1 != 0 { root.sqrt() } else { 1.0 };
    if n & 2 != 0 {
        out *= root;
    }
    let (mut left, mut square) = (n >> 2, v);
    while left != 0 {
        if left & 1 != 0 {
            out *= square;
        }
        left >>= 1;
        square *= square;
    }
    if quarters >= 0 {
        return out;
    }
    reciprocal.of(if out < f32::MIN_POSITIVE { f32::EPSILON } else { out })
}

impl Operator for FadeOut {
    type State = ();

    fn access(&self) -> Access {
        Access {
            // Ids are read even when no time is drawn.
            reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set() | Attribute::ID.set(),
            writes: Attribute::ALPHA.set(),
            initial: Attribute::ALPHA.set(),
            keep_order: false,
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        for i in 0..cx.particles.len() {
            let time = match self.random {
                Some(_) => {
                    let index = cx.particles.int(Attribute::ID, i).wrapping_add(cx.random.seed()).wrapping_add(cx.random.salt());
                    self.time(cx.random.at(index), cx.reciprocal)
                }
                None => self.time[0],
            };
            if let Some(x) = self.at(cx.age(i), cx.particles.float(Attribute::LIFETIME, i), time, cx.reciprocal) {
                let v = self.alpha(x, cx.particles.initial_float(Attribute::ALPHA, i));
                cx.particles.set_float(Attribute::ALPHA, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Reciprocal = Reciprocal::Exact;

    // 2684F0
    #[test]
    fn linear_over_the_last_seconds() {
        let f = FadeOut::new([0.5; 2], 1.0, false, false);
        assert_eq!(
            [f.at(1.5, 2.0, 0.5, R), f.at(1.625, 2.0, 0.5, R), f.at(1.75, 2.0, 0.5, R), f.at(9.0, 2.0, 0.5, R)],
            [None, Some(0.25), Some(0.5), Some(1.0)]
        );
        assert_eq!([f.alpha(0.25, 0.8), f.alpha(1.0, 0.8)], [0.6, 0.0]);
    }

    // 268820
    #[test]
    fn a_proportional_fade_counts_in_lifetimes() {
        let f = FadeOut::new([0.25; 2], 1.0, true, false);
        assert_eq!([f.at(3.0, 4.0, 0.25, R), f.at(3.5, 4.0, 0.25, R), f.at(4.0, 4.0, 0.25, R)], [None, Some(0.5), Some(1.0)]);
        // No life: born at its end at once.
        assert_eq!([f.at(0.0, 0.0, 0.25, R), f.at(0.1, 0.0, 0.25, R)], [None, Some(1.0)]);
    }

    // 268608, 2685DB
    #[test]
    fn an_s_curve_when_eased() {
        let f = FadeOut::new([0.5; 2], 1.0, false, true);
        assert_eq!([f.alpha(0.25, 1.0), f.alpha(0.5, 0.5), f.alpha(1.0, 1.0)], [0.84375, 0.25, 0.0]);
        // Only the eased form keeps a negative alpha out.
        assert_eq!([f.alpha(0.5, -1.0), FadeOut::new([0.5; 2], 1.0, false, false).alpha(0.5, -1.0)], [0.0, -0.5]);
    }

    // 268D28, 374410
    #[test]
    fn a_drawn_time_goes_by_quarter_powers() {
        let time = |exponent, r| FadeOut::new([1.0, 3.0], exponent, false, false).time(r, R);
        assert_eq!([time(1.0, 0.25), time(0.5, 0.25), time(-1.0, 0.25), time(0.6, 0.25)], [1.5, 2.0, 9.0, 2.0]);
        assert_eq!(FadeOut::new([2.0; 2], 0.5, false, false).time(0.25, R), 2.0);
    }

    // 1C9168
    #[test]
    fn a_range_from_zero_collapses() {
        let f = FadeOut::new([0.0, 3.0], 1.0, false, false);
        assert_eq!([f.time(0.0, R), f.time(0.9, R)], [f32::EPSILON; 2]);
        // At no time the particle is gone the moment its life is over.
        let none = FadeOut::new([0.0; 2], 1.0, false, false);
        assert_eq!([none.at(2.0, 2.0, 0.0, R), none.at(2.5, 2.0, 0.0, R)], [None, Some(1.0)]);
    }
}
