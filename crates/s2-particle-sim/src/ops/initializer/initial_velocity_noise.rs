// Gives new particles a velocity out of the noise where and when they are born.
use s2_particle_sim::noise;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_InitialVelocityNoise", list: List::Initializers, engine: &[0x140350, 0x13F4F0, 0x13F0F0, 0xBBC40], notes: &[], build };

/// Where each axis looks in the noise, from the same point.
const APART: [Vec3; 3] = [[0.0; 3], [100_000.5, 300_000.25, 9_000_001.0], [110_000.25, 310_000.75, 9_100_000.0]];

struct VelocityNoise {
    abs: Vec3,
    invert: Vec3,
    at: VectorValue,
    range: [VectorValue; 2],
    offset: FloatValue,
    scale: FloatValue,
    scale_at: FloatValue,
    transform: TransformValue,
    ignore_dt: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let set = b.transform_is_set("m_TransformInput")?;
    let noise = VelocityNoise {
        abs: b.vector("m_vecAbsVal")?,
        invert: b.vector("m_vecAbsValInv")?,
        at: b.vector_input("m_vecOffsetLoc")?,
        range: [b.vector_input("m_vecOutputMin")?, b.vector_input("m_vecOutputMax")?],
        offset: b.float_input("m_flOffset")?,
        scale: b.float_input("m_flNoiseScale")?,
        scale_at: b.float_input("m_flNoiseScaleLoc")?,
        transform: if set { b.transform("m_TransformInput")? } else { TransformValue::Identity },
        ignore_dt: b.bool("m_bIgnoreDt")?,
    };
    Ok(Built::initializer(noise))
}

impl VelocityNoise {
    /// The noise of each axis at a particle, without its sign where that is asked for.
    fn noise(&self, cx: &StepCx, i: usize, at: Vec3, [offset, scale, scale_at]: [f32; 3]) -> Vec3 {
        let position = cx.particles.vector(Attribute::POSITION, i);
        let time = (offset + cx.particles.float(Attribute::CREATION_TIME, i)) * scale;
        let p: Vec3 = std::array::from_fn(|k| (at[k] + position[k]) * scale_at + time);
        std::array::from_fn(|k| {
            let n = noise::value(math::add(p, APART[k]));
            if self.abs[k] != 0.0 {
                n.abs()
            } else {
                n
            }
        })
    }

    /// The velocity of an axis from its noise: the whole range for noise without sign, else both halves of it.
    fn speed(&self, cx: &StepCx, k: usize, n: f32, min: f32, max: f32) -> f32 {
        let share = if self.abs[k] != 0.0 { 1.0 } else { 0.5 };
        let range = max - min;
        let v = n * (range * share) + (min + range * (1.0 - share));
        if self.ignore_dt {
            v
        } else {
            v * cx.time.previous_dt
        }
    }

    fn throw(cx: &mut StepCx, i: usize, velocity: Vec3) {
        let before = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
        cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::sub(before, velocity));
    }
}

impl Initializer for VelocityNoise {
    type State = ();

    fn access(&self) -> Access {
        Access {
            reads: Attribute::CREATION_TIME.set() | Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(),
            writes: Attribute::PREVIOUS_POSITION.set(),
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let mut at = self.at.reader(cx, new.start);
        let [mut min, mut max] = self.range.each_ref().map(|v| v.reader(cx, new.start));
        let [offset, scale, scale_at] = [&self.offset, &self.scale, &self.scale_at].map(|v| v.reader(cx, new.clone()));
        let inverts = self.invert != [0.0; 3];
        for i in new {
            let (min, max, at) = (min.at(cx, i), max.at(cx, i), at.at(cx, i));
            let mut n = self.noise(cx, i, at, [offset.at(cx, i), scale.at(cx, i), scale_at.at(cx, i)]);
            // With any axis inverted, one by one the engine adds 1 to those and turns the others round.
            if inverts {
                n = std::array::from_fn(|k| if self.invert[k] == 0.0 { -n[k] } else { n[k] + 1.0 });
            }
            let mut velocity = std::array::from_fn(|k| self.speed(cx, k, n[k], min[k], max[k]));
            if self.transform != TransformValue::Identity {
                let born = cx.particles.float(Attribute::CREATION_TIME, i);
                velocity = math::rotate(self.transform.at(&cx.points, &cx.time, born).rotation, velocity);
            }
            Self::throw(cx, i, velocity);
        }
    }

    // Inputs are read from the first particle on, one rotation serves the batch and inverting is one minus.
    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        let first = groups.start * 4;
        let count = groups.len() * 4;
        let mut at = self.at.reader(cx, 0);
        let [mut min, mut max] = self.range.each_ref().map(|v| v.reader(cx, 0));
        let [offset, scale, scale_at] = [&self.offset, &self.scale, &self.scale_at].map(|v| v.reader(cx, 0..count));
        let born = cx.particles.float(Attribute::CREATION_TIME, first);
        let rotation = self.transform.at(&cx.points, &cx.time, born).rotation;
        let [x, y, z] = math::to_axes(rotation);
        for group in groups {
            let lanes: [usize; 4] = std::array::from_fn(|k| group * 4 + k);
            let at = lanes.map(|i| at.at(cx, i - first));
            let min = lanes.map(|i| min.at(cx, i - first));
            let max = lanes.map(|i| max.at(cx, i - first));
            for (lane, i) in lanes.into_iter().enumerate() {
                let j = i - first;
                let n = self.noise(cx, i, at[lane], [offset.at(cx, j), scale.at(cx, j), scale_at.at(cx, j)]);
                let n: Vec3 = std::array::from_fn(|k| if self.invert[k] == 0.0 { n[k] } else { 1.0 - n[k] });
                let mut v: Vec3 = std::array::from_fn(|k| self.speed(cx, k, n[k], min[lane][k], max[lane][k]));
                if self.transform != TransformValue::Identity {
                    v = std::array::from_fn(|k| (v[0] * x[k] + v[1] * y[k]) + v[2] * z[k]);
                }
                Self::throw(cx, i, v);
            }
        }
    }
}
