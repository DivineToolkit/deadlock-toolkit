// Raises a value from zero over the first part of a particle's life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_FadeInSimple",
    list: List::Operators,
    engine: &[0x1C9280],
    notes: &[Note::Rounding("the game divides by the fade time with the processor's approximate reciprocal")],
    build,
};

struct FadeIn {
    time: f32,
    field: Attribute,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let time = b.float("m_flFadeInTime")?;
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(FadeIn { time, field }))
}

impl FadeIn {
    /// What is there at `age`; `None` once the step before had passed the fade.
    fn at(&self, age: f32, age_before: f32, life: f32, r: Reciprocal) -> Option<f32> {
        let span = self.time * life;
        (age_before.max(0.0) < span).then(|| {
            let x = math::saturate(r.of(span) * age);
            (x * -2.0 + 3.0) * (x * x)
        })
    }
}

impl Operator for FadeIn {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(), writes: self.field.set(), initial: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        for i in 0..cx.particles.lanes() {
            let age_before = cx.time.previous - cx.particles.float(Attribute::CREATION_TIME, i);
            if let Some(part) = self.at(cx.age(i), age_before, cx.particles.float(Attribute::LIFETIME, i), cx.reciprocal) {
                // Whatever another operator has put there is replaced.
                let v = part * cx.particles.initial_float(self.field, i);
                cx.particles.set_float(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fade(time: f32) -> FadeIn {
        FadeIn { time, field: Attribute::ALPHA }
    }

    // 1C9360
    #[test]
    fn an_s_curve_over_the_start_of_life() {
        let (f, r) = (fade(0.5), Reciprocal::Exact);
        assert_eq!([f.at(0.0, 0.0, 2.0, r), f.at(0.25, 0.2, 2.0, r), f.at(0.5, 0.4, 2.0, r)], [Some(0.0), Some(0.15625), Some(0.5)]);
        assert_eq!(f.at(0.75, 0.7, 2.0, r), Some(0.84375));
    }

    // 1C9372: the age of the step before decides, so the last step still writes the whole value.
    #[test]
    fn one_step_past_the_end_gives_the_full_value() {
        let (f, r) = (fade(0.5), Reciprocal::Exact);
        assert_eq!([f.at(1.2, 0.9, 2.0, r), f.at(1.2, 1.0, 2.0, r)], [Some(1.0), None]);
        // A particle born after the step before counts from 0.
        assert_eq!(f.at(0.5, -0.1, 2.0, r), Some(0.5));
    }

    #[test]
    fn no_time_or_no_life_fades_nothing() {
        let r = Reciprocal::Exact;
        assert_eq!([fade(0.0).at(0.0, -1.0, 2.0, r), fade(0.5).at(0.0, -1.0, 0.0, r), fade(0.5).at(0.0, -1.0, -2.0, r)], [None, None, None]);
    }

    // 1C9396
    #[test]
    fn the_approximate_reciprocal() {
        assert_eq!(fade(0.5).at(0.5, 0.4, 2.0, Reciprocal::Approximate), Some((0.499_877_93_f32 * -2.0 + 3.0) * (0.499_877_93 * 0.499_877_93)));
    }
}
