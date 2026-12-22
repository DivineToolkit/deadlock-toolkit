// Raises the alpha from zero over a time drawn for each particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_FadeIn",
    list: List::Operators,
    engine: &[0x1C89B0],
    notes: &[Note::Rounding("the game divides by the lifetime and the fade time with the processor's approximate reciprocal")],
    build,
};

struct FadeIn {
    time: [f32; 2],
    exponent: f32,
    /// Takes the place in the fade from the part of the life gone by, not from the age.
    proportional: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let time = [b.float_or("m_flFadeInTimeMin", 0.25)?, b.float_or("m_flFadeInTimeMax", 0.25)?];
    let exponent = b.float_or("m_flFadeInTimeExp", 1.0)?.clamp(-255.0, 255.0);
    Ok(Built::operator(FadeIn { time, exponent, proportional: b.bool_or("m_bProportional", true)? }))
}

impl FadeIn {
    /// The particle's fade time for its draw `r`.
    fn span(&self, r: f32, reciprocal: Reciprocal) -> f32 {
        let [min, max] = self.time;
        math::quarter_power(r, math::truncate(self.exponent * 4.0), reciprocal) * (max - min) + min
    }

    /// The part of the value at creation that shows; `None` once the step before had passed the fade, which is counted
    /// in seconds even when the place in the fade is not.
    fn part(&self, span: f32, age: f32, age_before: f32, life: f32, r: Reciprocal) -> Option<f32> {
        (age_before.max(0.0) < span).then(|| {
            let at = if self.proportional { math::saturate(age * r.of(life)) } else { age };
            let x = math::saturate(r.of(span) * at);
            (x * -2.0 + 3.0) * (x * x)
        })
    }
}

impl Operator for FadeIn {
    type State = ();

    fn access(&self) -> Access {
        Access {
            reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set() | Attribute::ID.set(),
            writes: Attribute::ALPHA.set(),
            initial: Attribute::ALPHA.set(),
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let first = cx.random.seed().wrapping_add(cx.random.salt());
        // Equal times draw nothing.
        let same = self.time[0] == self.time[1];
        for i in 0..cx.particles.lanes() {
            let span = if same {
                self.time[0]
            } else {
                let id = cx.particles.int(Attribute::ID, i);
                self.span(cx.random.at(first.wrapping_add(id)), cx.reciprocal)
            };
            let age_before = cx.time.previous - cx.particles.float(Attribute::CREATION_TIME, i);
            let life = cx.particles.float(Attribute::LIFETIME, i);
            if let Some(part) = self.part(span, cx.age(i), age_before, life, cx.reciprocal) {
                let v = part * cx.particles.initial_float(Attribute::ALPHA, i);
                cx.particles.set_float(Attribute::ALPHA, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Reciprocal = Reciprocal::Exact;

    fn fade(proportional: bool) -> FadeIn {
        FadeIn { time: [0.5, 1.5], exponent: 1.0, proportional }
    }

    // 1C8D0C to 1C8E20: without the proportion the age itself runs through the fade.
    #[test]
    fn an_s_curve_over_the_age() {
        let f = fade(false);
        assert_eq!(f.part(1.0, 0.25, 0.2, 2.0, R), Some(0.15625));
        assert_eq!(f.part(1.0, 0.5, 0.4, 2.0, R), Some(0.5));
    }

    // 1C8AF0: the part of the life runs through a fade whose end is still in seconds.
    #[test]
    fn the_proportion_is_of_the_life() {
        let f = fade(true);
        assert_eq!(f.part(0.5, 0.5, 0.4, 2.0, R), Some(0.5));
        assert_eq!(f.part(0.5, 0.6, 0.5, 2.0, R), None);
        assert_eq!(f.part(0.5, 0.0, -0.1, 2.0, R), Some(0.0));
    }

    #[test]
    fn the_time_is_drawn_between_the_two() {
        assert_eq!([fade(true).span(0.0, R), fade(true).span(0.25, R), fade(true).span(1.0, R)], [0.5, 0.75, 1.5]);
        let square = FadeIn { exponent: 2.0, ..fade(true) };
        assert_eq!(square.span(0.5, R), 0.75);
    }

    #[test]
    fn no_time_fades_nothing() {
        assert_eq!(fade(false).part(0.0, 0.0, -1.0, 2.0, R), None);
    }
}
