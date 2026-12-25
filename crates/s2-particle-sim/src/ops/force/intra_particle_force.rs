// Particles near each other pull together or push apart. It looks at every two that come in question, one after the other:
// with `m_bUseAABB` off, or a pull that reaches across the system, 1,000 particles are half a million pairs a step.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_IntraParticleForce",
    list: List::Forces,
    engine: &[0x1178C0, 0x117A70, 0x117420],
    notes: &[Note::Rounding("above 1,024 particles the game adds the pairs up on several threads, in an order that changes")],
    build,
};

struct Between {
    attraction: Pull,
    repulsion: Pull,
    /// Only those near each other in the engine's tree, or all.
    near: bool,
}

/// Full up to `min` apart, nothing from `max` on.
struct Pull {
    min: f32,
    max: f32,
    strength: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::force(Between {
        attraction: Pull {
            min: b.float("m_flAttractionMinDistance")?,
            max: b.float("m_flAttractionMaxDistance")?,
            strength: b.float("m_flAttractionMaxStrength")?,
        },
        repulsion: Pull {
            min: b.float("m_flRepulsionMinDistance")?,
            max: b.float("m_flRepulsionMaxDistance")?,
            strength: b.float("m_flRepulsionMaxStrength")?,
        },
        near: b.bool("m_bUseAABB")?,
    }))
}

impl Pull {
    fn at(&self, squared: f32, strength: f32) -> Option<f32> {
        if self.max <= squared.sqrt() {
            return None;
        }
        let (min, max) = (self.min * self.min, self.max * self.max);
        let part = if min == max { f32::from(u8::from(squared - max < 0.0)) } else { 1.0 - math::saturate((squared - min) / (max - min)) };
        Some((self.strength * strength) * part)
    }
}

impl Between {
    fn add_pair(&self, particles: &Particles, strength: f32, total: &mut [Vec3], [a, b]: [usize; 2]) {
        let d = math::sub(particles.vector(Attribute::POSITION, b), particles.vector(Attribute::POSITION, a));
        let squared = (d[2] * d[2] + d[1] * d[1]) + d[0] * d[0];
        if squared <= f32::EPSILON {
            return;
        }
        if let Some(k) = self.attraction.at(squared, strength) {
            let pull = math::scale(d, k);
            total[a] = math::add(total[a], pull);
            total[b] = math::sub(total[b], pull);
        }
        if let Some(k) = self.repulsion.at(squared, strength) {
            let push = math::scale(d, k);
            total[a] = math::sub(total[a], push);
            total[b] = math::add(total[b], push);
        }
    }
}

impl Force for Between {
    type State = ();

    fn access(&self) -> Access {
        let reads = Attribute::POSITION.set() | Attribute::RADIUS.set() | Attribute::ALPHA.set();
        Access { reads, bounds: true, ..Access::default() }
    }

    fn add(&self, _: &mut (), cx: &mut StepCx, strength: f32, total: &mut [Vec3]) {
        if !cx.has_bounds() {
            return;
        }
        let mut each = |a, b| self.add_pair(&cx.particles, strength, total, [a, b]);
        if self.near {
            cx.each_near(self.attraction.max, each);
        } else {
            let count = cx.particles.len();
            (0..count).for_each(|a| (a + 1..count).for_each(|b| each(a, b)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 117A70
    #[test]
    fn it_falls_with_the_square_of_the_distance() {
        let pull = Pull { min: 1.0, max: 3.0, strength: 8.0 };
        assert_eq!([0.5, 1.0, 5.0, 9.0].map(|d| pull.at(d, 0.5)), [Some(4.0), Some(4.0), Some(2.0), None]);
        let sharp = Pull { min: 2.0, max: 2.0, strength: 8.0 };
        assert_eq!([3.0, 4.0].map(|d| sharp.at(d, 1.0)), [Some(8.0), None]);
    }
}
