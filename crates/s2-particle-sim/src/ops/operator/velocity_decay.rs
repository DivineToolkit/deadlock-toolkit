// Removes the particles that have become too slow.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_VelocityDecay",
    list: List::Operators,
    engine: &[0x1D76E0, 0x1D76C0],
    notes: &[Note::Rounding("the game divides by the step with the processor's approximate reciprocal")],
    build,
};

struct Slow {
    least: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Slow { least: b.float("m_flMinVelocity")?.max(0.001) }))
}

impl Slow {
    /// The squared way over the step once, against the squared speed.
    fn dies(&self, way: Vec3, per_second: f32) -> bool {
        let [x, y, z] = way;
        (z * z + (y * y + x * x)) * per_second <= self.least * self.least
    }
}

impl Operator for Slow {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let per_second = cx.reciprocal.of(cx.time.dt);
        for i in 0..cx.particles.len() {
            let way = math::sub(cx.particles.vector(Attribute::POSITION, i), cx.particles.vector(Attribute::PREVIOUS_POSITION, i));
            if self.dies(way, per_second) {
                cx.kill(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1801D7869
    #[test]
    fn a_slow_particle_ends() {
        let s = Slow { least: 2.0 };
        assert!(s.dies([1.0, 1.0, 1.0], 1.0));
        assert!(!s.dies([1.0, 2.0, 0.0], 1.0));
    }

    #[test]
    fn the_step_divides_the_square_once() {
        assert!(!Slow { least: 2.0 }.dies([1.0, 0.0, 0.0], 60.0));
    }

    // No number is never at most the least.
    #[test]
    fn a_still_particle_in_no_time_stays() {
        assert!(!Slow { least: 2.0 }.dies([0.0; 3], f32::INFINITY));
    }
}
