// Pushes every particle by a new random force each step.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RandomForce", list: List::Forces, engine: &[0x1101F0], notes: &[], build };

struct RandomForce {
    min: Vec3,
    max: Vec3,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let min = b.vector("m_MinForce")?;
    let max = b.vector("m_MaxForce")?;
    Ok(Built::force(RandomForce { min, max }))
}

impl RandomForce {
    /// Adds the force to four neighbours, from the numbers drawn for each axis.
    fn push(&self, strength: f32, draws: [[f32; 4]; 3], block: &mut [Vec3]) {
        for (lane, total) in block.iter_mut().enumerate() {
            *total = std::array::from_fn(|k| {
                let low = strength * self.min[k];
                (low + (strength * self.max[k] - low) * draws[k][lane]) + total[k]
            });
        }
    }
}

impl Force for RandomForce {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    // The second generator, a whole block of four at a time.
    fn add(&self, _: &mut (), cx: &mut StepCx, strength: f32, total: &mut [Vec3]) {
        for block in total.chunks_mut(4) {
            let draws = [(); 3].map(|()| cx.random.four());
            self.push(strength, draws, block);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORCE: RandomForce = RandomForce { min: [-2.0, 0.0, 4.0], max: [2.0, 8.0, 4.0] };

    // 1102D8 to 110336: each axis takes four numbers, one a neighbour.
    #[test]
    fn every_neighbour_takes_its_own_number() {
        let mut block = [[1.0, 0.0, 0.0]; 4];
        FORCE.push(1.0, [[0.0, 0.25, 0.5, 1.0], [0.5; 4], [0.9; 4]], &mut block);
        assert_eq!(block, [[-1.0, 4.0, 4.0], [0.0, 4.0, 4.0], [1.0, 4.0, 4.0], [3.0, 4.0, 4.0]]);
    }

    // 110206 to 110260: the strength scales both ends.
    #[test]
    fn the_strength_scales_the_force() {
        let mut block = [[0.0; 3]; 2];
        FORCE.push(0.5, [[1.0; 4], [0.25; 4], [0.0; 4]], &mut block);
        assert_eq!(block, [[1.0, 1.0, 2.0]; 2]);
    }

    #[test]
    fn no_particles_change_nothing() {
        let mut block: [Vec3; 0] = [];
        FORCE.push(1.0, [[0.0; 4]; 3], &mut block);
    }
}
