// Starts each new particle moving: along its control point's axes, in a random direction, or both.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_VelocityRandom",
    list: List::Initializers,
    engine: &[0x13E550, 0x123E70, 0x49970],
    notes: &[Note::Rounding("the cube root comes from another maths library than the game's")],
    build,
};

struct Velocity {
    speed: [FloatValue; 2],
    local: [VectorValue; 2],
    point: usize,
    ignore_dt: bool,
    /// The seed of the evenly spread speeds, when they are asked for.
    evenly: Option<i32>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let speed = [b.float_input("m_fSpeedMin")?, b.float_input("m_fSpeedMax")?];
    let local = [b.vector_input("m_LocalCoordinateSystemSpeedMin")?, b.vector_input("m_LocalCoordinateSystemSpeedMax")?];
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    let ignore_dt = b.bool("m_bIgnoreDT")?;
    let (evenly, seed) = b.object("m_randomnessParameters", |o| Ok((o.bool("m_bDistributeEvenly")?, o.int("m_nSeed")?)))?;
    Ok(Built::initializer(Velocity { speed, local, point, ignore_dt, evenly: evenly.then_some(seed) }))
}

/// The engine's parabola for a sine and cosine (`13EA2F`).
fn sin_cos(angle: f32) -> [f32; 2] {
    let x = angle * 0.31830987;
    let a = x.abs();
    let mut even = f32::from_bits((a + 8_388_608.0).to_bits() & !1) - 8_388_608.0;
    if a < even {
        even -= 2.0;
    }
    let f = a - even;
    let second = f >= 1.0;
    let g = f - if second { 1.0 } else { 0.0 };
    let v = g * (4.0 - g * 4.0);
    let sin = (v * v - v) * 0.225 + v;
    let cos = (1.0 - sin * sin).sqrt();
    let sin = if second != (x < 0.0) { -sin } else { sin };
    [sin, if (0.5..=1.5).contains(&f) { -cos } else { cos }]
}

/// A unit direction from three draws: a point in the ball, made unit length.
fn direction(r: [f32; 3]) -> Vec3 {
    let [u1, u2, u3] = r.map(|r| r * 0.9999 + 0.0001);
    let z = (u1 + u1) - 1.0;
    let p = u3.powf(0.33333334);
    let [sin, cos] = sin_cos(u2 * 6.2831855);
    let xy = (1.0 - z * z).sqrt() * p;
    math::unit([xy * cos, xy * sin, p * z])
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

impl Velocity {
    /// A speed between the two corners, along the point's axes at the particle's birth; `n` counts the spread ones.
    fn along(&self, cx: &mut StepCx, born: f32, [min, max]: [Vec3; 2], n: &mut i32) -> Vec3 {
        let r = match self.evenly {
            Some(seed) => {
                let seed = if seed < 0 { seed.wrapping_add(cx.random.seed()) } else { seed };
                let number = seed.wrapping_add(*n);
                *n = n.wrapping_add(1);
                spread(number)
            }
            None => {
                // The system's seed counts twice here.
                let query = cx.random.reserve(3).wrapping_add(cx.random.seed());
                std::array::from_fn(|k| cx.random.drawn(query.wrapping_add(k as i32)))
            }
        };
        let [x, y, z]: Vec3 = std::array::from_fn(|k| (max[k] - min[k]) * r[k] + min[k]);
        let time = cx.time;
        // The axes of the frame before only for a birth at its very end (`49970`).
        let before = time.dt != 0.0 && born == time.current - time.dt;
        let axes = if before { cx.points.previous(self.point) } else { cx.points.get(self.point) };
        std::array::from_fn(|k| (axes.forward[k] * x + axes.left[k] * y) + axes.up[k] * z)
    }

    /// `n` is the number of the first evenly spread speed drawn here.
    fn set(&self, cx: &mut StepCx, new: Range<usize>, mut n: i32) {
        // The engine reads the vectors as if the first new particle were number 0 (`13E5E5`).
        let mut local = self.local.each_ref().map(|v| v.reader(cx, 0));
        let speed = self.speed.each_ref().map(|v| v.reader(cx, new.clone()));
        let first = new.start;
        for i in new {
            let corners = local.each_mut().map(|v| v.at(cx, i - first));
            let [low, high] = speed.each_ref().map(|v| v.at(cx, i));
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let mut velocity = if corners == [[0.0; 3]; 2] { [0.0; 3] } else { self.along(cx, born, corners, &mut n) };
            if high != 0.0 || low != 0.0 {
                let outward = direction([cx.random.query(), cx.random.query(), cx.random.query()]);
                let by = (high - low) * cx.random.query() + low;
                velocity = math::add(velocity, math::scale(outward, by));
            }
            if !self.ignore_dt {
                velocity = math::scale(velocity, cx.time.previous_dt);
            }
            let previous = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::sub(previous, velocity));
        }
    }
}

impl Initializer for Velocity {
    /// Where the groups of the last batch ended, so that the particles after them are numbered on.
    type State = Option<usize>;

    fn access(&self) -> Access {
        let reads = Attribute::POSITION.set() | Attribute::CREATION_TIME.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads, writes: Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    // One particle at a time, each call numbers from the particles of earlier frames alone.
    fn run(&self, grouped: &mut Option<usize>, cx: &mut StepCx, new: Range<usize>) {
        let past = if *grouped == Some(new.start) { new.start - cx.now().birth.first } else { 0 };
        let n = cx.emitted_before().wrapping_add(past as i32);
        self.set(cx, new, n);
    }

    fn run_groups(&self, grouped: &mut Option<usize>, cx: &mut StepCx, groups: Range<usize>) {
        *grouped = Some(groups.end * 4);
        let past = groups.start * 4 - cx.now().birth.first;
        let n = cx.emitted_before().wrapping_add(past as i32);
        self.set(cx, groups.start * 4..groups.end * 4, n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3, within: f32) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < within), "{a:?} {b:?}");
    }

    // 13E991: u1 gives the height, u2 the turn, u3 only a length that is divided out again.
    #[test]
    fn a_direction_is_of_unit_length() {
        let draw = |u: f32| (u - 0.0001) / 0.9999;
        near(direction([draw(0.5), draw(0.25), 0.7]), [0.0, 1.0, 0.0], 0.002);
        near(direction([draw(0.75), draw(0.5), 0.2]), [-(0.75_f32.sqrt()), 0.0, 0.5], 0.002);
        near(direction([1.0, 0.3, 0.9]), [0.0, 0.0, 1.0], 1e-6);
    }

    // 123E9A
    #[test]
    fn evenly_spread_speeds_mirror_the_digits() {
        near(spread(6), [0.375, 2.0 / 9.0, 0.24], 1e-6);
    }
}
