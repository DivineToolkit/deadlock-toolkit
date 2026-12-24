// Gives new particles a value out of the noise where and when they are born.
use s2_particle_sim::noise;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_CreationNoise", list: List::Initializers, engine: &[0x1484D0, 0x148220], notes: &[], build };

struct CreationNoise {
    field: Attribute,
    abs: bool,
    invert: bool,
    offset: f32,
    /// The two ends, in radians for an angle.
    min: f32,
    max: f32,
    scale: f32,
    scale_at: f32,
    offset_at: Vec3,
    world_time: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let angle = [Attribute::ROTATION, Attribute::YAW, Attribute::PITCH].contains(&field);
    let end = |v: f32| if angle { v * f32::from_bits(0x3C8E_FA35) } else { v };
    let noise = CreationNoise {
        field,
        abs: b.bool("m_bAbsVal")?,
        invert: b.bool("m_bAbsValInv")?,
        offset: b.float("m_flOffset")?,
        min: end(b.float("m_flOutputMin")?),
        max: end(b.float("m_flOutputMax")?),
        scale: b.float("m_flNoiseScale")?,
        scale_at: b.float("m_flNoiseScaleLoc")?,
        offset_at: b.vector("m_vecOffsetLoc")?,
        world_time: b.float("m_flWorldTimeScale")?,
    };
    Ok(Built::initializer(noise))
}

impl CreationNoise {
    /// Where a particle looks in the noise, `born` being the creation time the engine loaded.
    fn place(&self, position: Vec3, born: f32, clock: f32) -> Vec3 {
        let time = (born + self.offset) * self.scale + clock;
        std::array::from_fn(|k| (position[k] + self.offset_at[k]) * self.scale_at + time)
    }

    /// The value of the field from the noise.
    fn value(&self, noise: f32) -> f32 {
        let mut n = if self.abs { noise.abs() } else { noise };
        if self.invert {
            n = 1.0 - n;
        }
        let share = if self.abs { 1.0 } else { 0.5 };
        let range = self.max - self.min;
        let v = n * (range * share) + ((1.0 - share) * range + self.min);
        if self.field == Attribute::ALPHA || self.field == Attribute::ALPHA2 {
            math::saturate(v)
        } else {
            v
        }
    }

    fn set(&self, cx: &mut StepCx, i: usize, born: f32, clock: f32) {
        let p = self.place(cx.particles.vector(Attribute::POSITION, i), born, clock);
        cx.particles.set_float(self.field, i, self.value(noise::value(p)));
    }
}

impl Initializer for CreationNoise {
    type State = ();

    fn access(&self) -> Access {
        let reads = Attribute::POSITION.set() | Attribute::CREATION_TIME.set();
        Access { reads, writes: self.field.set(), ..Access::default() }
    }

    // Slot 23: a batch stays whole with an explicit seed too.
    fn stays_whole(&self) -> bool {
        true
    }

    // `148570`: the whole run takes the creation time of its first particle.
    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        if new.is_empty() {
            return;
        }
        let born = cx.particles.float(Attribute::CREATION_TIME, new.start);
        let clock = cx.clock() * self.world_time;
        for i in new {
            self.set(cx, i, born, clock);
        }
    }

    // `148300`: the creation times of the first group serve every group, lane by lane. The clock is left out.
    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        let born: [f32; 4] = std::array::from_fn(|k| cx.particles.float(Attribute::CREATION_TIME, groups.start * 4 + k));
        for group in groups {
            for (k, born) in born.into_iter().enumerate() {
                self.set(cx, group * 4 + k, born, 0.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(field: Attribute, abs: bool, invert: bool, [min, max]: [f32; 2]) -> CreationNoise {
        CreationNoise { field, abs, invert, offset: 2.0, min, max, scale: 0.5, scale_at: 0.25, offset_at: [4.0, 0.0, -4.0], world_time: 0.0 }
    }

    // 1485F0 to 1486D0
    #[test]
    fn the_time_moves_all_three_axes() {
        let o = op(Attribute::RADIUS, false, false, [0.0, 1.0]);
        assert_eq!(o.place([0.0, 8.0, 12.0], 4.0, 0.0), [4.0, 5.0, 5.0]);
        assert_eq!(o.place([0.0, 8.0, 12.0], 4.0, 2.5), [6.5, 7.5, 7.5]);
    }

    // 1486F0 to 148780: both halves of the range for noise with its sign, else the whole of it.
    #[test]
    fn the_noise_spans_the_range() {
        let signed = op(Attribute::RADIUS, false, false, [10.0, 20.0]);
        assert_eq!([signed.value(-1.0), signed.value(0.0), signed.value(1.0)], [10.0, 15.0, 20.0]);
        let abs = op(Attribute::RADIUS, true, false, [10.0, 20.0]);
        assert_eq!([abs.value(-0.5), abs.value(0.25)], [15.0, 12.5]);
    }

    // 148740: inverting is one minus, after the sign was taken.
    #[test]
    fn inverting_follows_the_sign() {
        let o = op(Attribute::RADIUS, true, true, [0.0, 8.0]);
        assert_eq!(o.value(-0.25), 6.0);
        assert_eq!(op(Attribute::RADIUS, false, true, [0.0, 8.0]).value(-0.25), 9.0);
    }

    #[test]
    fn an_alpha_stays_between_0_and_1() {
        let o = op(Attribute::ALPHA, false, false, [-1.0, 3.0]);
        assert_eq!([o.value(-1.0), o.value(1.0)], [0.0, 1.0]);
    }
}
