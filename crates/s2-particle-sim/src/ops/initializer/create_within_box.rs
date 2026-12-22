// Places each new particle in a box round a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_CreateWithinBox", list: List::Initializers, engine: &[0x138180, 0x137BF0, 0xC23E0], notes: &[], build };

struct WithinBox {
    min: VectorValue,
    max: VectorValue,
    point: usize,
    local: bool,
    /// The seed of the evenly spread points, when they are asked for.
    evenly: Option<i32>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let min = b.vector_input("m_vecMin")?;
    let max = b.vector_input("m_vecMax")?;
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    let local = b.bool("m_bLocalSpace")?;
    let (evenly, seed) = b.object("m_randomnessParameters", |o| Ok((o.bool("m_bDistributeEvenly")?, o.int("m_nSeed")?)))?;
    // The new code is only run to be compared and logged, before the code this reads; whether it draws is not followed.
    b.expect_false("m_bUseNewCode")?;
    Ok(Built::initializer(WithinBox { min, max, point, local, evenly: evenly.then_some(seed) }))
}

/// The digits of `n` mirrored behind the point, `step` being one part of `base`.
fn mirrored(mut n: i32, base: i32, step: f32) -> f32 {
    let (mut part, mut out) = (1.0, 0.0);
    loop {
        part *= step;
        out += (n % base) as f32 * part;
        n /= base;
        if n <= 0 {
            return out;
        }
    }
}

/// A point of the evenly spread sequence in the unit box.
fn spread(n: i32) -> Vec3 {
    let n = n & i32::MAX;
    [mirrored(n, 2, 0.5), mirrored(n, 3, 0.33333334), mirrored(n, 5, 0.2)]
}

fn inside(min: Vec3, max: Vec3, r: Vec3) -> Vec3 {
    std::array::from_fn(|k| (max[k] - min[k]) * r[k] + min[k])
}

impl WithinBox {
    /// Where the box is when the particle is born: the point between the last frame and this one, and in local space
    /// its axes, which are the last frame's only for a birth at its very end (`C23E0`).
    fn place(&self, cx: &StepCx, born: f32, offset: Vec3) -> Vec3 {
        let time = cx.time;
        let now = cx.points.get(self.point);
        let before = cx.points.previous(self.point);
        let at: Vec3 = if time.dt == 0.0 {
            now.position
        } else {
            let t = ((time.dt - (time.current - born)) / time.dt).max(0.0);
            std::array::from_fn(|k| (now.position[k] - before.position[k]) * t + before.position[k])
        };
        if !self.local {
            return math::add(at, offset);
        }
        let axes = if time.dt != 0.0 && born == time.current - time.dt { before } else { now };
        let [x, y, z] = offset;
        std::array::from_fn(|k| (axes.forward[k] * x + axes.up[k] * z) + (axes.left[k] * y + at[k]))
    }

    /// `first` numbers the evenly spread points: the particle at `first.0` takes number `first.1`.
    fn set(&self, cx: &mut StepCx, new: Range<usize>, first: (usize, i32)) {
        let mut min = self.min.reader(cx, new.start);
        let mut max = self.max.reader(cx, new.start);
        let previous = cx.is_pending(Attribute::PREVIOUS_POSITION);
        for i in new {
            let (low, high) = (min.at(cx, i), max.at(cx, i));
            let r = match self.evenly {
                Some(seed) => {
                    let seed = if seed < 0 { seed.wrapping_add(cx.random.seed()) } else { seed };
                    spread(seed.wrapping_add(first.1).wrapping_add((i - first.0) as i32))
                }
                None => {
                    // The system's seed counts twice here.
                    let query = cx.random.reserve(3).wrapping_add(cx.random.seed());
                    std::array::from_fn(|k| cx.random.drawn(query.wrapping_add(k as i32)))
                }
            };
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let position = self.place(cx, born, inside(low, high, r));
            cx.particles.set_vector(Attribute::POSITION, i, position);
            if previous {
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, position);
            }
        }
    }
}

impl Initializer for WithinBox {
    /// Where the groups of the last batch ended, so that the particles after them are numbered on.
    type State = Option<usize>;

    fn access(&self) -> Access {
        Access { reads: Attribute::CREATION_TIME.set(), writes: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    // One particle at a time, each call numbers from the particles of earlier frames alone.
    fn run(&self, grouped: &mut Option<usize>, cx: &mut StepCx, new: Range<usize>) {
        let first = if *grouped == Some(new.start) { cx.now().birth.first } else { new.start };
        let before = cx.emitted_before();
        self.set(cx, new, (first, before));
    }

    fn run_groups(&self, grouped: &mut Option<usize>, cx: &mut StepCx, groups: Range<usize>) {
        *grouped = Some(groups.end * 4);
        let first = cx.now().birth.first;
        let before = cx.emitted_before();
        self.set(cx, groups.start * 4..groups.end * 4, (first, before));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1386F0, 1386B0, 138670
    #[test]
    fn evenly_spread_points_mirror_the_digits() {
        let near = |a: Vec3, b: Vec3| assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6), "{a:?} {b:?}");
        near(spread(0), [0.0; 3]);
        near(spread(1), [0.5, 1.0 / 3.0, 0.2]);
        near(spread(2), [0.25, 2.0 / 3.0, 0.4]);
        // 6 is 110 in twos, 20 in threes and 11 in fives.
        near(spread(6), [0.375, 2.0 / 9.0, 0.24]);
        near(spread(i32::MIN | 1), spread(1));
    }

    // 13871A
    #[test]
    fn a_corner_pair_may_run_backwards() {
        assert_eq!(inside([0.0, 10.0, -2.0], [8.0, 6.0, -2.0], [0.25, 0.5, 0.75]), [2.0, 8.0, -2.0]);
    }
}
