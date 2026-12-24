// A force that goes from one value to another as each particle ages.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_TimeVaryingForce", list: List::Forces, engine: &[0x1125C0], notes: &[], build };

struct Varying {
    /// The ages at which the change starts and ends.
    start: f32,
    end: f32,
    from: Vec3,
    to: Vec3,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let start = b.float("m_flStartLerpTime")?;
    let from = b.vector("m_StartingForce")?;
    let end = b.float("m_flEndLerpTime")?;
    let to = b.vector("m_EndingForce")?;
    Ok(Built::force(Varying { start, end, from, to }))
}

impl Varying {
    /// The share of the way at an age; with no time between the two, a broken age stays broken.
    fn share(&self, age: f32) -> f32 {
        let x = (age - self.start) * (1.0 / (self.end - self.start));
        let held = if 1.0 < x { 1.0 } else { x };
        if 0.0 > held {
            0.0
        } else {
            held
        }
    }

    fn add_to(&self, age: f32, strength: f32, total: Vec3) -> Vec3 {
        let t = self.share(age);
        std::array::from_fn(|k| {
            let from = strength * self.from[k];
            ((strength * self.to[k] - from) * t + from) + total[k]
        })
    }
}

impl Force for Varying {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::CREATION_TIME.set(), ..Access::default() }
    }

    fn add(&self, _: &mut (), cx: &mut StepCx, strength: f32, total: &mut [Vec3]) {
        for (i, force) in total.iter_mut().enumerate() {
            let age = cx.time.current - cx.particles.float(Attribute::CREATION_TIME, i);
            *force = self.add_to(age, strength, *force);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORCE: Varying = Varying { start: 1.0, end: 3.0, from: [0.0, 4.0, 0.0], to: [8.0, 0.0, 0.0] };

    // 1126C1 to 1126F7
    #[test]
    fn goes_over_and_is_held_at_both_ends() {
        assert_eq!([0.0, 2.0, 5.0].map(|age| FORCE.add_to(age, 1.0, [0.0; 3])), [[0.0, 4.0, 0.0], [4.0, 2.0, 0.0], [8.0, 0.0, 0.0]]);
    }

    #[test]
    fn the_strength_scales_the_force_added() {
        assert_eq!(FORCE.add_to(2.0, 0.5, [1.0, 1.0, 1.0]), [3.0, 2.0, 1.0]);
    }

    #[test]
    fn no_time_between_is_a_step() {
        let step = Varying { start: 1.0, end: 1.0, ..FORCE };
        assert_eq!([step.share(0.5), step.share(2.0)], [0.0, 1.0]);
        assert!(step.share(1.0).is_nan());
    }
}
