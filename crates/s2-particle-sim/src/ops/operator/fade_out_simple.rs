// Fades a value to zero over the last part of a particle's life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_FadeOutSimple",
    list: List::Operators,
    engine: &[0x1C94A0],
    notes: &[Note::Rounding("the game divides by the lifetime and the fade time with the processor's approximate reciprocal")],
    build,
};

struct FadeOut {
    time: f32,
    field: Attribute,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let time = b.float("m_flFadeOutTime")?;
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(FadeOut { time, field }))
}

impl FadeOut {
    /// What is left at `age`; `None` before the fade starts.
    fn at(&self, age: f32, life: f32, r: Reciprocal) -> Option<f32> {
        let t = age * r.of(life);
        let start = 1.0 - self.time;
        (start < t).then(|| {
            let x = math::saturate((t - start) * r.of(self.time));
            1.0 - (x * -2.0 + 3.0) * (x * x)
        })
    }
}

impl Operator for FadeOut {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(), writes: self.field.set(), initial: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        for i in 0..cx.particles.lanes() {
            if let Some(left) = self.at(cx.age(i), cx.particles.float(Attribute::LIFETIME, i), cx.reciprocal) {
                let faded = left * cx.particles.initial_float(self.field, i);
                // It never raises a value another operator has lowered.
                let v = faded.min(cx.particles.float(self.field, i));
                cx.particles.set_float(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1C9560
    #[test]
    fn an_s_curve_over_the_end_of_life() {
        let f = FadeOut { time: 0.5, field: Attribute::ALPHA };
        let r = Reciprocal::Exact;
        assert_eq!([f.at(0.4, 2.0, r), f.at(1.0, 2.0, r)], [None, None]);
        assert_eq!([f.at(1.25, 2.0, r), f.at(1.5, 2.0, r), f.at(2.0, 2.0, r), f.at(9.0, 2.0, r)], [Some(0.84375), Some(0.5), Some(0.0), Some(0.0)]);
        // The engine does not look at the sign of the life here.
        assert_eq!(f.at(1.0, -1.0, r), None);
    }
}
