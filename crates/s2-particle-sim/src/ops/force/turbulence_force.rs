// Pushes particles by four octaves of noise taken at their positions.
use s2_particle_sim::noise;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_TurbulenceForce", list: List::Forces, engine: &[0x112790], notes: &[], build };

struct Turbulence {
    /// How fine each octave is, and how hard it pushes along each axis.
    octaves: [(f32, Vec3); 4],
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut octave = |scale, amount| Ok::<_, BuildError>((b.float(scale)?, b.vector(amount)?));
    let octaves = [
        octave("m_flNoiseCoordScale0", "m_vecNoiseAmount0")?,
        octave("m_flNoiseCoordScale1", "m_vecNoiseAmount1")?,
        octave("m_flNoiseCoordScale2", "m_vecNoiseAmount2")?,
        octave("m_flNoiseCoordScale3", "m_vecNoiseAmount3")?,
    ];
    Ok(Built::force(Turbulence { octaves }))
}

impl Turbulence {
    fn push(&self, position: Vec3, total: Vec3) -> Vec3 {
        self.octaves.iter().fold(total, |total, &(scale, amount)| math::add(math::mul(amount, noise::vector(math::scale(position, scale))), total))
    }
}

impl Force for Turbulence {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), ..Access::default() }
    }

    // The engine leaves the strength out.
    fn add(&self, _: &mut (), cx: &mut StepCx, _strength: f32, total: &mut [Vec3]) {
        for (i, total) in total.iter_mut().enumerate() {
            *total = self.push(cx.particles.vector(Attribute::POSITION, i), *total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_octave_adds_its_own_noise() {
        let mut octaves = [(1.0, [0.0; 3]); 4];
        octaves[1] = (2.0, [1.0, 2.0, 3.0]);
        let p = [0.3, 0.4, 0.5];
        let [x, y, z] = noise::vector([0.6, 0.8, 1.0]);
        assert_eq!(Turbulence { octaves }.push(p, [0.0; 3]), [x, 2.0 * y, 3.0 * z]);
    }
}
