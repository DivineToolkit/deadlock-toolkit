// Keeps the particles in turn at places along a curve between control points.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_MaintainSequentialPath",
    list: List::Operators,
    engine: &[0x1FC4D0, 0x1FC390, 0x4D1A0],
    notes: &[Note::Rounding("the game makes the way to a place unit length with the processor's approximate root")],
    build,
};

struct Path {
    spread: FloatValue,
    count: FloatValue,
    cohesion: FloatValue,
    tolerance: f32,
    looped: bool,
    use_particle_count: bool,
    start: i32,
    mid: i32,
    end: i32,
    shape: math::PathShape,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let spread = b.float_input("m_fMaxDistance")?;
    let cohesion = b.float_input("m_flCohesionStrength")?;
    let count = b.float_input("m_flNumToAssign")?;
    let tolerance = b.float("m_flTolerance")?;
    let looped = b.bool("m_bLoop")?;
    let use_particle_count = b.bool("m_bUseParticleCount")?;
    let (start, mid, end, shape) = b.object("m_PathParams", |o| {
        let start = o.int("m_nStartControlPointNumber")?.clamp(0, 63);
        let mid = o.int("m_nMidControlPointNumber")?.clamp(-1, 63);
        let end = o.int("m_nEndControlPointNumber")?.clamp(0, 63);
        let offsets = [o.vector("m_vStartPointOffset")?, o.vector("m_vMidPointOffset")?, o.vector("m_vEndOffset")?];
        let shape = math::PathShape { offsets, bulge_control: o.int("m_nBulgeControl")?, bulge: o.float("m_flBulge")?, mid_point: o.float("m_flMidPoint")? };
        Ok((start, mid, end, shape))
    })?;
    Ok(Built::operator(Path { spread, count, cohesion, tolerance, looped, use_particle_count, start, mid, end, shape }))
}

/// Whose turn it is.
#[derive(Debug, Clone, Default)]
struct Turn {
    at: i32,
    /// The part of the path from one place to the next.
    step: f32,
    direction: i32,
    /// Where the two ends were when it last ran.
    seen: [Vec3; 2],
}

fn step_of(count: f32) -> f32 {
    if count <= 1.0 {
        0.0
    } else {
        1.0 / (count - 1.0)
    }
}

/// What the particles are moved towards in one step.
struct Pull {
    spread: f32,
    keep: f32,
}

impl Pull {
    /// `p` as far from `target` as it may stay.
    fn moved(&self, p: Vec3, target: Vec3, reciprocal: Reciprocal) -> Vec3 {
        let d = math::sub(p, target);
        // A little is added so that a particle in its place has a length.
        let square = ((d[0] * d[0] + f32::EPSILON) + d[1] * d[1]) + d[2] * d[2];
        let per = reciprocal.refined_root(square);
        let amount = ((d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]).sqrt().min(self.spread) * self.keep;
        std::array::from_fn(|k| (per * d[k]) * amount + target[k])
    }
}

impl Path {
    /// The place for the particle whose turn it is, and on to the next.
    fn place(&self, turn: &mut Turn, count: f32) -> f32 {
        let mut at = turn.at;
        if at as f32 >= count || at < 0 {
            if self.looped {
                (turn.at, at) = (0, 0);
            } else {
                turn.direction = turn.direction.wrapping_neg();
                at = at.min(math::truncate(count).wrapping_sub(1)).max(1);
                turn.at = at;
            }
        }
        turn.at = turn.at.wrapping_add(turn.direction);
        at as f32 * turn.step
    }

    /// Whether both ends are still within the tolerance of where they were; remembers them when not.
    fn rests(&self, turn: &mut Turn, ends: [Vec3; 2]) -> bool {
        if self.tolerance.is_nan() || self.tolerance <= 0.0 {
            return false;
        }
        // The tolerance is held against the square of the distance.
        let near = |a: Vec3, b: Vec3| {
            let d = math::sub(a, b);
            self.tolerance > (d[1] * d[1] + d[0] * d[0]) + d[2] * d[2]
        };
        if near(ends[0], turn.seen[0]) && near(ends[1], turn.seen[1]) {
            return true;
        }
        turn.seen = ends;
        false
    }

    /// The curve as the points are now.
    fn curve(&self, cx: &StepCx) -> [Vec3; 3] {
        let now = |point: i32| {
            let (now, before) = (cx.points.get(point as usize).position, cx.points.previous(point as usize).position);
            // Between the last frame and this one at its very end, which can differ from the point by rounding.
            if cx.time.dt == 0.0 {
                now
            } else {
                std::array::from_fn(|k| (now[k] - before[k]) + before[k])
            }
        };
        let through = (self.mid >= 0).then(|| now(self.mid));
        let forward = cx.points.get(if self.shape.bulge_control == 2 { self.end } else { self.start } as usize).forward;
        self.shape.curve([now(self.start), now(self.end)], through, forward, [0, 1, 2].map(|k| cx.random.drawn(k)))
    }
}

impl Operator for Path {
    type State = Turn;

    fn access(&self) -> Access {
        let both = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads: both, writes: both, ..Access::default() }
    }

    fn create(&self, _: &mut Random) -> Turn {
        // Only a count that is a plain number is known before the effect runs.
        let count = self.count.literal().unwrap_or(0.0);
        Turn { at: 0, step: step_of(count), direction: 1, seen: [[f32::MAX; 3]; 2] }
    }

    /// The class has no slot 21: the turns go on over a restart.
    fn restart(&self, _: &mut Turn, _: &mut StepCx) {}

    fn run(&self, turn: &mut Turn, cx: &mut StepCx, _: f32) {
        let ends = [self.start, self.end].map(|p| cx.points.get(p as usize).position);
        if self.rests(turn, ends) {
            return;
        }
        let spread = self.spread.collection(cx);
        let pull = Pull { spread, keep: 1.0 - self.cohesion.collection(cx) };
        let mut count = self.count.collection(cx);
        if self.use_particle_count {
            count = cx.particles.len() as f32;
        }
        // Any other count starts the turns over every step.
        if self.use_particle_count || self.count.literal().is_none() {
            turn.step = step_of(count);
            turn.at = 0;
        }
        for i in 0..cx.particles.len() {
            let [start, mid, end] = self.curve(cx);
            let t = self.place(turn, count);
            let target: Vec3 = std::array::from_fn(|k| {
                let a = (mid[k] - start[k]) * t + start[k];
                let b = (end[k] - mid[k]) * t + mid[k];
                (b - a) * t + a
            });
            for field in [Attribute::POSITION, Attribute::PREVIOUS_POSITION] {
                let v = pull.moved(cx.particles.vector(field, i), target, cx.reciprocal);
                cx.particles.set_vector(field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(looped: bool, tolerance: f32) -> Path {
        Path {
            spread: 0.0.into(),
            count: 3.0.into(),
            cohesion: 1.0.into(),
            tolerance,
            looped,
            use_particle_count: false,
            start: 0,
            mid: -1,
            end: 1,
            shape: math::PathShape { offsets: [[0.0; 3]; 3], bulge_control: 0, bulge: 0.0, mid_point: 0.5 },
        }
    }

    fn walk(looped: bool) -> [f32; 7] {
        let mut turn = Turn { at: 0, step: step_of(3.0), direction: 1, seen: [[0.0; 3]; 2] };
        [(); 7].map(|()| path(looped, 0.0).place(&mut turn, 3.0))
    }

    // 1FCF9D to 1FD6A0
    #[test]
    fn the_places_go_round_or_back_and_forth() {
        assert_eq!(walk(true), [0.0, 0.5, 1.0, 0.0, 0.5, 1.0, 0.0]);
        // Turning back gives the end twice.
        assert_eq!(walk(false), [0.0, 0.5, 1.0, 1.0, 0.5, 0.0, 0.5]);
        assert_eq!([step_of(5.0), step_of(1.0), step_of(0.0)], [0.25, 0.0, 0.0]);
    }

    // 1FD320 to 1FD3F0
    #[test]
    fn a_particle_keeps_part_of_its_way_from_the_place_up_to_the_greatest_distance() {
        let at = |spread, keep| Pull { spread, keep }.moved([4.0, 6.0, 0.0], [1.0, 2.0, 0.0], Reciprocal::Exact).map(|v| (v * 1e4).round() / 1e4);
        assert_eq!(at(100.0, 1.0), [4.0, 6.0, 0.0]);
        assert_eq!(at(100.0, 0.5), [2.5, 4.0, 0.0]);
        assert_eq!(at(2.5, 1.0), [2.5, 4.0, 0.0]);
        assert_eq!(at(0.0, 1.0), [1.0, 2.0, 0.0]);
        assert_eq!(Pull { spread: 1.0, keep: 1.0 }.moved([7.0; 3], [7.0; 3], Reciprocal::Exact), [7.0; 3]);
    }

    // 1FC52A: the square of the distance against the tolerance.
    #[test]
    fn ends_that_hardly_moved_leave_the_particles_alone() {
        let op = path(true, 4.0);
        let mut turn = op.create(&mut Random::new(std::sync::Arc::new(crate::tables::Tables::substitute()), 0));
        let ends = [[0.0; 3], [10.0, 0.0, 0.0]];
        assert!(!op.rests(&mut turn, ends));
        assert!(op.rests(&mut turn, [[1.9, 0.0, 0.0], ends[1]]));
        assert!(!op.rests(&mut turn, [[2.0, 0.0, 0.0], ends[1]]));
        assert!(!path(true, 0.0).rests(&mut turn, ends));
    }
}
