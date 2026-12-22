// Pushes particles by noise taken at their positions.
use s2_particle_sim::noise;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_CurlNoiseForce", list: List::Forces, engine: &[0x112DF0, 0x112AE0], notes: &[], build };

/// Which of the engine's noises pushes; the third, a cell noise, is not one this crate has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    Curl,
}

struct CurlNoise {
    kind: Kind,
    frequency: VectorValue,
    scale: VectorValue,
    offset: VectorValue,
    offset_rate: VectorValue,
    /// Only the cell noise uses them, but the engine sets them up for every kind, and a varying one draws then.
    worley: [FloatValue; 2],
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let frequency = b.vector_input("m_vecNoiseFreq")?;
    let scale = b.vector_input("m_vecNoiseScale")?;
    let offset = b.vector_input("m_vecOffset")?;
    let offset_rate = b.vector_input("m_vecOffsetRate")?;
    let worley = [b.float_input("m_flWorleySeed")?, b.float_input("m_flWorleyJitter")?];
    let kind = match b.choice("m_nNoiseType")? {
        0 => Kind::Plain,
        1 => Kind::Curl,
        other => return Err(BuildError(Reason::Field { field: format!("m_nNoiseType = {other}") })),
    };
    Ok(Built::force(CurlNoise { kind, frequency, scale, offset, offset_rate, worley }))
}

/// Where the noise is taken: the offset has moved on by its rate, and the frequency stretches the position.
fn place(position: Vec3, frequency: Vec3, offset: Vec3, rate: Vec3, time: f32) -> Vec3 {
    std::array::from_fn(|k| (offset[k] + rate[k] * time) + position[k] * frequency[k])
}

impl Force for CurlNoise {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), ..Access::default() }
    }

    fn add(&self, _: &mut (), cx: &mut StepCx, strength: f32, total: &mut [Vec3]) {
        let count = total.len();
        let mut frequency = self.frequency.reader(cx, 0);
        let mut scale = self.scale.reader(cx, 0);
        let mut offset = self.offset.reader(cx, 0);
        let mut offset_rate = self.offset_rate.reader(cx, 0);
        for v in &self.worley {
            v.reader(cx, 0..count);
        }
        let time = cx.time.current;
        for (i, total) in total.iter_mut().enumerate() {
            // The engine reads the rate before the offset, which shows when both draw.
            let (f, s) = (frequency.at(cx, i), scale.at(cx, i));
            let rate = offset_rate.at(cx, i);
            let from = offset.at(cx, i);
            let p = place(cx.particles.vector(Attribute::POSITION, i), f, from, rate, time);
            let noise = match self.kind {
                Kind::Plain => noise::vector(p),
                Kind::Curl => noise::curl(cx.random.tables(), p),
            };
            *total = math::add(math::scale(math::mul(noise, s), strength), *total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1134A9 to 1134FA
    #[test]
    fn the_place_of_the_noise() {
        let at = |position, time| place(position, [2.0, 3.0, 4.0], [10.0, 20.0, 30.0], [1.0, -1.0, 0.5], time);
        assert_eq!(at([0.0; 3], 0.0), [10.0, 20.0, 30.0]);
        assert_eq!(at([1.0, 2.0, 3.0], 0.0), [12.0, 26.0, 42.0]);
        // The frequency does not stretch the offset or its rate.
        assert_eq!(at([1.0, 2.0, 3.0], 2.0), [14.0, 24.0, 43.0]);
    }
}
