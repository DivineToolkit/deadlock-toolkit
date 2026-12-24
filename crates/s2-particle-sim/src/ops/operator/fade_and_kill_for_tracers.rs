// Fades alpha over a particle's life; one past it cuts a step short where the life ended and is killed a step later.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_FadeAndKillForTracers",
    list: List::Operators,
    engine: &[0x1C8410, 0x1C7C20],
    notes: &[Note::Rounding("the game divides by the lifetime and the fade times with the processor's approximate reciprocal")],
    build,
};

struct Fade {
    fade_in: [f32; 2],
    fade_out: [f32; 2],
    alpha: [f32; 2],
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut fade_in = [b.float("m_flStartFadeInTime")?, b.float("m_flEndFadeInTime")?];
    let mut fade_out = [b.float("m_flStartFadeOutTime")?, b.float("m_flEndFadeOutTime")?];
    // The times are put in order after loading, as for the plain fade and kill.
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
    let alpha = [b.float("m_flStartAlpha")?, b.float("m_flEndAlpha")?];
    Ok(Built::operator(Fade { fade_in, fade_out, alpha }))
}

fn s_curve(x: f32) -> f32 {
    (x * -2.0 + 3.0) * (x * x)
}

impl Fade {
    /// The alpha at `t`, the age as a part of the life, of a particle still alive.
    fn at(&self, t: f32, alpha: f32, initial: f32, r: Reciprocal) -> f32 {
        let [from, to] = self.alpha;
        let mut out = alpha;
        let [start, end] = self.fade_in;
        if start <= t && t < end {
            let low = initial * from;
            out = s_curve(math::saturate((t - start) * r.of(end - start))) * (initial - low) + low;
        }
        let [start, end] = self.fade_out;
        if start <= t && t < end {
            out = s_curve(math::saturate((t - start) * r.of(end - start))) * (initial * to - initial) + initial;
        }
        out
    }
}

impl Operator for Fade {
    type State = ();

    fn access(&self) -> Access {
        let moved = Attribute::POSITION.set() | Attribute::TRAIL_LENGTH.set();
        Access {
            reads: moved | Attribute::LIFETIME.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::CREATION_TIME.set(),
            writes: moved | Attribute::ALPHA.set(),
            initial: Attribute::ALPHA.set(),
            ..Access::default()
        }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let (now, dt) = (cx.time.current, cx.time.dt);
        for i in 0..cx.particles.lanes() {
            let life = cx.particles.float(Attribute::LIFETIME, i);
            let creation = cx.particles.float(Attribute::CREATION_TIME, i);
            let age = now - creation;
            if life > age || life.is_nan() || age.is_nan() {
                let alpha = cx.particles.float(Attribute::ALPHA, i);
                let initial = cx.particles.initial_float(Attribute::ALPHA, i);
                let out = self.at(age * cx.reciprocal.of(life), alpha, initial, cx.reciprocal);
                cx.particles.set_float(Attribute::ALPHA, i, out);
                continue;
            }
            let before = (now - dt) - creation;
            if life <= before {
                cx.kill(i);
            } else if before < life {
                let part = (life - before) / dt;
                // The game reads and writes these in the first four, at the dying particle's place in its own four.
                let j = i % 4;
                let previous = cx.particles.vector(Attribute::PREVIOUS_POSITION, j);
                let way = math::sub(cx.particles.vector(Attribute::POSITION, j), previous);
                cx.particles.set_vector(Attribute::POSITION, j, math::add(math::scale(way, part), previous));
                let trail = cx.particles.float(Attribute::TRAIL_LENGTH, j);
                cx.particles.set_float(Attribute::TRAIL_LENGTH, j, trail * part);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fade() -> Fade {
        Fade { fade_in: [0.0, 0.5], fade_out: [0.5, 1.0], alpha: [0.0, 0.0] }
    }

    // 1C8634
    #[test]
    fn fades_in_and_out_from_the_initial_alpha() {
        let at = |t| fade().at(t, 0.3, 0.8, Reciprocal::Exact);
        assert_eq!([at(0.0), at(0.25), at(0.5), at(0.75)], [0.0, 0.4, 0.8, 0.4]);
        // The end of a range is outside it.
        assert_eq!(at(1.0), 0.3);
    }
}
