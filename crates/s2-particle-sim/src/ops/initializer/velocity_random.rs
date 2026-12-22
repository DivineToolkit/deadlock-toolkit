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

impl Velocity {
    /// A speed between the two corners, along the point's axes at the particle's birth; `n` counts the spread ones.
    fn along(&self, cx: &mut StepCx, born: f32, [min, max]: [Vec3; 2], n: &mut i32) -> Vec3 {
        let r = match self.evenly {
            Some(seed) => {
                let seed = if seed < 0 { seed.wrapping_add(cx.random.seed()) } else { seed };
                let number = seed.wrapping_add(*n);
                *n = n.wrapping_add(1);
                math::spread(number)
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

    fn set(&self, cx: &mut StepCx, new: Range<usize>) {
        let mut n = cx.batch_number();
        // `13E5E5`
        let mut local = self.local.each_ref().map(|v| v.reader_from_zero(cx));
        let speed = self.speed.each_ref().map(|v| v.reader(cx));
        for i in new {
            let corners = local.each_mut().map(|v| v.at(cx, i));
            let [low, high] = speed.each_ref().map(|v| v.at(cx, i));
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let mut velocity = if corners == [[0.0; 3]; 2] { [0.0; 3] } else { self.along(cx, born, corners, &mut n) };
            if high != 0.0 || low != 0.0 {
                let outward = math::unit(math::ball([cx.random.query(), cx.random.query(), cx.random.query()]).0);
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
    type State = ();

    fn access(&self) -> Access {
        let reads = Attribute::POSITION.set() | Attribute::CREATION_TIME.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads, writes: Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        self.set(cx, new);
    }

    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        self.set(cx, groups.start * 4..groups.end * 4);
    }
}
