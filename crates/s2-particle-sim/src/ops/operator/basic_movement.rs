// Moves particles: speed is the distance of the last step, slowed by drag and pulled by gravity.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_BasicMovement",
    list: List::Operators,
    engine: &[0x1C51F0],
    notes: &[Note::Rounding("the drag's exponential comes from another maths library than the game's")],
    build,
};

struct Movement {
    gravity: VectorValue,
    drag: FloatValue,
    constraint_passes: i32,
}

/// Files ask for 3 at most. Two ropes on the same particles use up all there are, so more could take minutes.
const MOST_PASSES: i32 = 16;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let gravity = b.vector_input("m_Gravity")?;
    let drag = b.float_input("m_fDrag")?;
    b.expect_false("m_bUseNewCode")?;
    let constraint_passes = b.int("m_nMaxConstraintPasses")?;
    if constraint_passes > MOST_PASSES {
        return Err(BuildError(Reason::Field { field: format!("m_nMaxConstraintPasses = {constraint_passes}") }));
    }
    // Read by the new code only.
    b.ignore(&["m_massControls"]);
    Ok(Built::operator(Movement { gravity, drag, constraint_passes }))
}

/// How much of the last step's distance the next one covers.
fn damping(drag: f32, dt: f32, previous_dt: f32) -> f32 {
    let drag = math::saturate(drag).min(0.9999999);
    (dt / previous_dt) * (((1.0 - drag).ln() / 0.033333335) * dt).exp()
}

impl Operator for Movement {
    type State = ();

    fn access(&self) -> Access {
        Access {
            reads: Attribute::CREATION_TIME.set() | Attribute::FORCE_SCALE.set(),
            writes: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(),
            ..Access::default()
        }
    }

    fn takes_forces(&self) -> bool {
        true
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let gravity = self.gravity.collection(cx);
        let damp = damping(self.drag.collection(cx), cx.time.dt, cx.time.previous_dt);
        // Gravity and then each force, before the step is squared into them.
        let mut total = vec![gravity; cx.particles.lanes()];
        cx.add_forces(&mut total);
        let per_step = cx.time.dt * cx.time.dt;
        for (i, total) in total.into_iter().enumerate() {
            let pull = math::scale(total, per_step);
            let from = cx.particles.vector(Attribute::POSITION, i);
            let before = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
            let force = cx.particles.float(Attribute::FORCE_SCALE, i);
            let to = std::array::from_fn(|k| from[k] + ((from[k] - before[k]) * damp + force * pull[k]));
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, to);
        }
        // 1C5810
        cx.particles.swap(Attribute::POSITION, Attribute::PREVIOUS_POSITION);
        cx.enforce_constraints(self.constraint_passes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1C5339: velocity 100 stored over the first step's 0.05 s is 5 units.
    #[test]
    fn the_first_step_moves_by_the_speed() {
        let dt = 1.0 / 60.0;
        assert_eq!(5.0 * damping(0.0, dt, 0.05), 1.666_666_7);
        assert!((damping(0.1, dt, dt) - 0.948_683_3).abs() < 1e-6);
        assert!((5.0 * damping(0.1, dt, 0.05) - 1.581_139).abs() < 1e-5);
    }

    #[test]
    fn drag_is_limited() {
        assert_eq!(damping(-3.0, 0.1, 0.1), 1.0);
        assert_eq!(damping(5.0, 0.1, 0.1), damping(0.9999999, 0.1, 0.1));
        assert!(damping(5.0, 0.1, 0.1) > 0.0);
    }
}
