// Moves each new particle by a random offset between two.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_PositionOffset", list: List::Initializers, engine: &[0x13A500, 0x13AED0], notes: &[], build };

struct PositionOffset {
    min: VectorValue,
    max: VectorValue,
    /// Turns the offset, for local coordinates.
    transform: Option<TransformValue>,
    proportional: bool,
    /// The seed of the evenly spread numbers that stand in for random ones.
    even: Option<i32>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let min = b.vector_input_or("m_OffsetMin", [0.0; 3])?;
    let max = b.vector_input_or("m_OffsetMax", [0.0; 3])?;
    let transform = if b.bool_or("m_bLocalCoords", false)? {
        Some(b.transform("m_TransformInput")?)
    } else {
        b.ignore(&["m_TransformInput"]);
        None
    };
    let proportional = b.bool_or("m_bProportional", false)?;
    let even = b.object("m_randomnessParameters", |b| {
        let even = b.bool_or("m_bDistributeEvenly", false)?;
        let seed = b.int_or("m_nSeed", -1)?;
        // Their count leaves out what earlier emitters made in the same step; this crate's does not.
        b.expect("m_bDistributeEvenly", !even);
        Ok(even.then_some(seed))
    })?;
    Ok(Built::initializer(PositionOffset { min, max, transform, proportional, even }))
}

/// The digits of `n` in `base`, mirrored behind the point.
fn mirrored(mut n: i32, base: i32) -> f32 {
    let step = 1.0 / base as f32;
    let (mut scale, mut out) = (1.0, 0.0);
    loop {
        scale *= step;
        out += (n % base) as f32 * scale;
        n /= base;
        if n <= 0 {
            return out;
        }
    }
}

impl PositionOffset {
    /// Three numbers from 0 to 1 for one particle, which is number `count` of the system.
    fn draws(&self, cx: &mut StepCx, count: i32) -> [f32; 3] {
        let seed = cx.random.seed();
        match self.even {
            Some(own) => {
                let own = if own < 0 { own.wrapping_add(seed) } else { own };
                let n = own.wrapping_add(count) & i32::MAX;
                [mirrored(n, 2), mirrored(n, 3), mirrored(n, 5)]
            }
            None => {
                // The seed counts twice here (`13A971`).
                let first = cx.random.reserve(3).wrapping_add(seed);
                std::array::from_fn(|k| cx.random.drawn(first.wrapping_add(k as i32)))
            }
        }
    }

    fn turned(&self, cx: &StepCx, offset: Vec3) -> Vec3 {
        let Some(transform) = self.transform else { return offset };
        math::rotate(transform.at(&cx.points, &cx.time, cx.time.current).rotation, offset)
    }

    /// The group form turns by the three axes of the rotation instead (`13AF9B`).
    fn turned_in_group(&self, cx: &StepCx, offset: Vec3) -> Vec3 {
        let Some(transform) = self.transform else { return offset };
        let rotation = transform.at(&cx.points, &cx.time, cx.time.current).rotation;
        let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|axis| math::rotate(rotation, axis));
        std::array::from_fn(|k| (offset[0] * x[k] + offset[1] * y[k]) + offset[2] * z[k])
    }

    fn offset(&self, cx: &StepCx, i: usize, min: Vec3, max: Vec3, t: [f32; 3]) -> Vec3 {
        let offset: Vec3 = std::array::from_fn(|k| (max[k] - min[k]) * t[k] + min[k]);
        if !self.proportional {
            return offset;
        }
        math::scale(offset, cx.particles.float(Attribute::RADIUS, i))
    }

    /// Moves the particle and where it was, so that it gains no speed.
    fn shift(cx: &mut StepCx, i: usize, by: Vec3) {
        for a in [Attribute::POSITION, Attribute::PREVIOUS_POSITION] {
            let at = math::add(by, cx.particles.vector(a, i));
            cx.particles.set_vector(a, i, at);
        }
    }
}

/// The number the system counts particle `i` of this batch as.
fn count_of(cx: &StepCx, i: usize) -> i32 {
    let birth = cx.now().birth;
    birth.emitted.wrapping_add(i.wrapping_sub(birth.first) as i32)
}

impl Initializer for PositionOffset {
    type State = ();

    fn access(&self) -> Access {
        let writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads: writes | Attribute::RADIUS.set(), writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        // The engine reads the bounds from the first particle of the system on, not from the first new one (`13A683`):
        // what differs between particles comes from the old ones.
        let first = new.start;
        let mut min = self.min.reader(cx, 0);
        let mut max = self.max.reader(cx, 0);
        for i in new {
            let (lo, hi) = (min.at(cx, i - first), max.at(cx, i - first));
            let count = count_of(cx, i);
            let t = self.draws(cx, count);
            let offset = self.turned(cx, self.offset(cx, i, lo, hi, t));
            Self::shift(cx, i, offset);
        }
    }

    // `13AED0`: the four neighbours draw from the last to the first.
    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        let first = groups.start * 4;
        // As one by one (`13B1C4`).
        let mut min = self.min.reader(cx, 0);
        let mut max = self.max.reader(cx, 0);
        let mut count = count_of(cx, first);
        for group in groups {
            let lanes: [usize; 4] = std::array::from_fn(|k| group * 4 + k);
            let lo = lanes.map(|i| min.at(cx, i - first));
            let hi = lanes.map(|i| max.at(cx, i - first));
            for k in (0..4).rev() {
                let i = lanes[k];
                let t = self.draws(cx, count);
                count = count.wrapping_add(1);
                let offset = self.turned_in_group(cx, self.offset(cx, i, lo[k], hi[k], t));
                Self::shift(cx, i, offset);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 13A880..13A935
    #[test]
    fn mirrored_digits() {
        assert_eq!([0, 1, 2, 5].map(|n| mirrored(n, 2)), [0.0, 0.5, 0.25, 0.625]);
        assert!((mirrored(5, 3) - (2.0 / 3.0 + 1.0 / 9.0)).abs() < 1e-6);
        assert!((mirrored(7, 5) - (2.0 / 5.0 + 1.0 / 25.0)).abs() < 1e-6);
    }
}
