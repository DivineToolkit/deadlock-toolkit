// Moves each new particle's creation back by a part of its lifetime that noise at its place gives.
use s2_particle_sim::noise;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_AgeNoise", list: List::Initializers, engine: &[0x14E060], notes: &[], build };

struct AgeNoise {
    absolute: bool,
    invert: bool,
    offset: f32,
    /// The least and the greatest part of the lifetime.
    part: [f32; 2],
    time_scale: f32,
    place_scale: f32,
    place_offset: Vec3,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::initializer(AgeNoise {
        absolute: b.bool("m_bAbsVal")?,
        invert: b.bool("m_bAbsValInv")?,
        offset: b.float("m_flOffset")?,
        part: [b.float("m_flAgeMin")?, b.float("m_flAgeMax")?],
        time_scale: b.float("m_flNoiseScale")?,
        place_scale: b.float("m_flNoiseScaleLoc")?,
        place_offset: b.vector("m_vecOffsetLoc")?,
    }))
}

impl AgeNoise {
    /// Where the noise is read for a particle at `at` born at `born`.
    fn place(&self, at: Vec3, born: f32) -> Vec3 {
        let time = (born + self.offset) * self.time_scale;
        std::array::from_fn(|k| (at[k] + self.place_offset[k]) * self.place_scale + time)
    }

    /// The part of the lifetime a noise value stands for, between 0 and 1.
    fn part(&self, noise: f32) -> f32 {
        let at_zero = if self.absolute { 1.0 } else { 0.5 };
        let noise = if self.absolute { noise.abs() } else { noise };
        let noise = if self.invert { 1.0 - noise } else { noise };
        let [min, max] = self.part;
        let range = max - min;
        let part = (range * at_zero) * noise + ((1.0 - at_zero) * range + min);
        math::saturate(part)
    }
}

impl Initializer for AgeNoise {
    type State = ();

    fn access(&self) -> Access {
        let reads = Attribute::POSITION.set() | Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set();
        Access { reads, writes: Attribute::CREATION_TIME.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        for i in new {
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let at = cx.particles.vector(Attribute::POSITION, i);
            let part = self.part(noise::value_of_one(self.place(at, born)));
            let lifetime = cx.particles.float(Attribute::LIFETIME, i);
            cx.particles.set_float(Attribute::CREATION_TIME, i, born - part * lifetime);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(absolute: bool, invert: bool) -> AgeNoise {
        AgeNoise { absolute, invert, offset: 1.0, part: [0.2, 0.6], time_scale: 2.0, place_scale: 0.5, place_offset: [2.0, 0.0, -4.0] }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    // 14E18C to 14E1F2: the place and the time, each by its own scale.
    #[test]
    fn the_noise_is_read_by_place_and_time() {
        assert_eq!(with(false, false).place([4.0, 6.0, 8.0], 0.5), [6.0, 6.0, 5.0]);
    }

    // 14E0B5 to 14E0CB: a signed noise spreads round the middle, a positive one over the range.
    #[test]
    fn the_noise_spans_the_two_ages() {
        let signed = with(false, false);
        assert!([(-1.0, 0.2), (0.0, 0.4), (1.0, 0.6)].into_iter().all(|(n, p)| near(signed.part(n), p)));
        let absolute = with(true, false);
        assert!(near(absolute.part(-0.5), 0.4) && near(absolute.part(0.0), 0.2));
        assert!(near(with(true, true).part(-0.25), 0.5));
    }

    // 14E23B to 14E256
    #[test]
    fn the_part_stays_between_0_and_1() {
        let wide = AgeNoise { part: [-1.0, 3.0], ..with(false, false) };
        assert_eq!([wide.part(-1.0), wide.part(1.0), wide.part(f32::NAN)], [0.0, 1.0, 0.0]);
    }
}
