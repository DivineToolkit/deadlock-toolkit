// Fades alpha in and out over a particle's life and kills particles past it.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_FadeAndKill",
    list: List::Operators,
    engine: &[0x1C7C90, 0x1C7C20],
    notes: &[Note::Rounding("the game divides by the lifetime and the fade times with the processor's approximate reciprocal")],
    build,
};

struct FadeAndKill {
    fade_in: [f32; 2],
    fade_out: [f32; 2],
    alpha: [f32; 2],
    keep_order: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let fade_in = [b.float("m_flStartFadeInTime")?, b.float("m_flEndFadeInTime")?];
    let fade_out = [b.float("m_flStartFadeOutTime")?, b.float("m_flEndFadeOutTime")?];
    let (fade_in, fade_out) = ordered(fade_in, fade_out);
    Ok(Built::operator(FadeAndKill {
        fade_in,
        fade_out,
        alpha: [b.float("m_flStartAlpha")?, b.float("m_flEndAlpha")?],
        keep_order: b.bool("m_bForcePreserveParticleOrder")?,
    }))
}

/// The times as the engine puts them right after loading (`1C7C20`).
fn ordered(mut fade_in: [f32; 2], mut fade_out: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    for range in [&mut fade_in, &mut fade_out] {
        if range[0] > range[1] {
            range[1] = range[0];
        }
    }
    for k in 0..2 {
        if fade_in[k] > fade_out[k] {
            std::mem::swap(&mut fade_in[k], &mut fade_out[k]);
        }
    }
    (fade_in, fade_out)
}

fn s_curve(x: f32) -> f32 {
    (x * -2.0 + 3.0) * (x * x)
}

impl FadeAndKill {
    /// The alpha at `age`; `None` for a particle past its life.
    fn at(&self, age: f32, life: f32, alpha: f32, initial: f32, r: Reciprocal) -> Option<f32> {
        if life < age {
            return None;
        }
        let t = age * r.of(life);
        let [from, to] = self.alpha;
        let mut out = alpha;
        let [start, end] = self.fade_in;
        if start <= t && t < end {
            let low = initial * from;
            out = s_curve(math::saturate((t - start) * r.of(end - start))) * (initial - low) + low;
        }
        let [start, end] = self.fade_out;
        if start <= t && t < end {
            out = s_curve(math::saturate(r.of(end - start) * (t - start))) * (initial * to - initial) + initial;
        }
        Some(out)
    }
}

impl Operator for FadeAndKill {
    type State = ();

    fn access(&self) -> Access {
        Access {
            reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(),
            writes: Attribute::ALPHA.set(),
            initial: Attribute::ALPHA.set(),
            keep_order: self.keep_order,
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        for i in 0..cx.particles.lanes() {
            let alpha = cx.particles.float(Attribute::ALPHA, i);
            let initial = cx.particles.initial_float(Attribute::ALPHA, i);
            let out = self.at(cx.age(i), cx.particles.float(Attribute::LIFETIME, i), alpha, initial, cx.reciprocal);
            if out.is_none() {
                cx.kill(i);
            }
            let mut out = out.unwrap_or(alpha);
            // Below full strength every particle is blended, so an untouched value can change in its last bit.
            if strength < 1.0 {
                out = out * strength + alpha * (1.0 - strength);
            }
            cx.particles.set_float(Attribute::ALPHA, i, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(fade_in: [f32; 2], fade_out: [f32; 2], alpha: [f32; 2]) -> FadeAndKill {
        FadeAndKill { fade_in, fade_out, alpha, keep_order: false }
    }

    // 1C7F40
    #[test]
    fn fades_in_and_out_from_the_initial_alpha() {
        let f = op([0.0, 0.5], [0.5, 1.0], [0.0, 0.0]);
        let at = |age| f.at(age, 2.0, 0.3, 0.8, Reciprocal::Exact);
        assert_eq!([at(0.0), at(0.5), at(1.5)], [Some(0.0), Some(0.4), Some(0.4)]);
        // A quarter of the way the curve is at 0.15625.
        assert_eq!(at(0.25), Some(0.125));
        // The end of a range is outside it: the alpha stays what it was.
        assert_eq!(at(2.0), Some(0.3));
        assert_eq!(op([0.0, 0.25], [0.75, 1.0], [0.0, 0.0]).at(1.0, 2.0, 0.3, 0.8, Reciprocal::Exact), Some(0.3));
    }

    // 1C7FBC
    #[test]
    fn only_a_particle_past_its_life_dies() {
        let f = op([0.0, 0.5], [0.5, 1.0], [1.0, 0.0]);
        let at = |age, life| f.at(age, life, 0.7, 1.0, Reciprocal::Exact);
        assert_eq!([at(2.001, 2.0), at(0.1, 0.0), at(0.1, -1.0)], [None; 3]);
        // No life and no age gives no number, which is in no range.
        assert_eq!(at(0.0, 0.0), Some(0.7));
    }

    #[test]
    fn the_fade_out_wins_where_the_ranges_overlap() {
        let f = op([0.0, 1.0], [0.0, 1.0], [0.0, 3.0]);
        assert_eq!(f.at(0.5, 1.0, 0.0, 0.5, Reciprocal::Exact), Some(1.0));
    }

    // 1C7C20
    #[test]
    fn times_are_put_in_order() {
        assert_eq!(ordered([0.6, 0.2], [0.8, 1.0]), ([0.6, 0.6], [0.8, 1.0]));
        assert_eq!(ordered([0.9, 1.0], [0.1, 0.4]), ([0.1, 0.4], [0.9, 1.0]));
        assert_eq!(ordered([0.0, 0.9], [0.5, 0.3]), ([0.0, 0.5], [0.5, 0.9]));
    }
}
