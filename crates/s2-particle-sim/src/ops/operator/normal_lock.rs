// Turns each particle's normal as a control point turns.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_NormalLock", list: List::Operators, engine: &[0x1FF810, 0x1FF800], notes: &[], build };

struct NormalLock {
    point: usize,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(NormalLock { point: b.int("m_nControlPointNumber")?.max(0) as usize }))
}

/// A control point's axes side by side, and its position (`C23E0`).
fn matrix(p: ControlPoint) -> math::Matrix {
    std::array::from_fn(|r| [p.forward[r], p.left[r], p.up[r], p.position[r]])
}

/// `normal` after the part `share` of the turn from `before` to `now`.
fn turned(now: &math::Matrix, before: &math::Matrix, normal: Vec3, share: f32) -> Vec3 {
    let rows = math::between(now, before).map(|[x, y, z, _]| [x, y, z]);
    let to = math::turn(&rows, normal);
    std::array::from_fn(|k| (to[k] - normal[k]) * share + normal[k])
}

impl Operator for NormalLock {
    /// Where the point was on the last run.
    type State = Option<math::Matrix>;

    fn access(&self) -> Access {
        Access { reads: Attribute::NORMAL.set() | Attribute::CREATION_TIME.set(), writes: Attribute::NORMAL.set(), ..Access::default() }
    }

    /// The class has no slot 21: the first turn after a restart is from where the point was before it.
    fn restart(&self, _: &mut Option<math::Matrix>, _: &mut StepCx) {}

    fn run(&self, state: &mut Option<math::Matrix>, cx: &mut StepCx, _: f32) {
        let time = cx.time;
        let at = |t| matrix(cx.points.born_at_frame(self.point, &time, t));
        let before = state.unwrap_or_else(|| at(time.current - time.dt));
        let now = at(time.current);
        *state = Some(now);
        if time.dt <= 0.0 {
            return;
        }
        for i in 0..cx.particles.len() {
            // One born within the step follows for as long as it has lived.
            let share = cx.age(i).min(time.dt) * (1.0 / time.dt);
            let normal = cx.particles.vector(Attribute::NORMAL, i);
            cx.particles.set_vector(Attribute::NORMAL, i, turned(&now, &before, normal, share));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use math::Matrix;

    const BEFORE: Matrix = [[1.0, 0.0, 0.0, 7.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
    /// A quarter turn about up, moved away.
    const NOW: Matrix = [[0.0, -1.0, 0.0, 50.0], [1.0, 0.0, 0.0, 9.0], [0.0, 0.0, 1.0, 0.0]];

    // 1FF9A0 to 1FFA10
    #[test]
    fn the_normal_turns_and_does_not_move() {
        assert_eq!(turned(&NOW, &BEFORE, [1.0, 0.0, 0.5], 1.0), [0.0, 1.0, 0.5]);
        assert_eq!(turned(&BEFORE, &BEFORE, [0.0, 3.0, 4.0], 1.0), [0.0, 3.0, 4.0]);
    }

    #[test]
    fn a_young_particle_goes_part_of_the_straight_way() {
        assert_eq!(turned(&NOW, &BEFORE, [1.0, 0.0, 0.0], 0.5), [0.5, 0.5, 0.0]);
        assert_eq!(turned(&NOW, &BEFORE, [1.0, 0.0, 0.0], 0.0), [1.0, 0.0, 0.0]);
    }

    // The point's axes are the matrix's columns.
    #[test]
    fn the_axes_stand_side_by_side() {
        let p = ControlPoint { position: [1.0, 2.0, 3.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
        assert_eq!(matrix(p), [[0.0, -1.0, 0.0, 1.0], [1.0, 0.0, 0.0, 2.0], [0.0, 0.0, 1.0, 3.0]]);
    }
}
