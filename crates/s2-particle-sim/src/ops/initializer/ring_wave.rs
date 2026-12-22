// Places new particles on a turned ring round a transform, with a ball of jitter, and throws them outwards.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_RingWave",
    list: List::Initializers,
    engine: &[0x125E70, 0x124750, 0x124A00],
    notes: &[Note::Rounding("the cube root and the ring's sine come from another maths library than the game's")],
    build,
};

struct Ring {
    per_orbit: FloatValue,
    radius: FloatValue,
    thickness: FloatValue,
    speed: [FloatValue; 2],
    pitch: FloatValue,
    yaw: FloatValue,
    roll: FloatValue,
    transform: TransformValue,
    even: bool,
    flat_velocity: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let ring = Ring {
        per_orbit: b.float_input("m_flParticlesPerOrbit")?,
        radius: b.float_input("m_flInitialRadius")?,
        thickness: b.float_input("m_flThickness")?,
        speed: [b.float_input("m_flInitialSpeedMin")?, b.float_input("m_flInitialSpeedMax")?],
        pitch: b.float_input("m_flPitch")?,
        yaw: b.float_input("m_flYaw")?,
        roll: b.float_input("m_flRoll")?,
        transform: b.transform("m_TransformInput")?,
        even: b.bool("m_bEvenDistribution")?,
        flat_velocity: b.bool("m_bXYVelocityOnly")?,
    };
    Ok(Built::initializer(ring))
}

/// The engine's parabola for a sine and cosine (`131728`).
fn parabola(angle: f32) -> [f32; 2] {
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

/// A point of the unit ball from three draws.
fn jitter(r: [f32; 3]) -> Vec3 {
    let [u1, u2, u3] = r.map(|r| r * 0.9999 + 0.0001);
    let z = (u1 + u1) - 1.0;
    let p = u3.powf(0.33333334);
    let [sin, cos] = parabola(u2 * 6.2831855);
    let xy = (1.0 - z * z).sqrt() * p;
    [xy * cos, xy * sin, p * z]
}

/// The rows of the rotation by pitch, yaw and roll in degrees (`364800`).
fn rows([pitch, yaw, roll]: Vec3) -> [Vec3; 3] {
    let [(sp, cp), (sy, cy), (sr, cr)] = [pitch, yaw, roll].map(|a| (a * 0.017_453_292).sin_cos());
    let (srsp, crsp) = (sr * sp, cr * sp);
    [[cp * cy, srsp * cy - cr * sy, crsp * cy + sr * sy], [cp * sy, srsp * sy + cr * cy, crsp * sy - sr * cy], [-sp, sr * cp, cr * cp]]
}

impl Initializer for Ring {
    /// How many particles it has placed; the next one's place on the ring follows from it.
    type State = u32;

    fn access(&self) -> Access {
        Access { reads: Attribute::CREATION_TIME.set(), writes: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    /// The ring goes on where it was.
    fn restart(&self, _: &mut u32, _: &mut StepCx) {}

    fn run(&self, placed: &mut u32, cx: &mut StepCx, new: Range<usize>) {
        if *placed >= !(new.len() as u32) {
            *placed = 0;
        }
        let mut per_orbit = self.per_orbit.collection(cx);
        let [radius, thickness, speed_min, speed_max, pitch, yaw, roll] =
            [&self.radius, &self.thickness, &self.speed[0], &self.speed[1], &self.pitch, &self.yaw, &self.roll].map(|v| v.reader(cx));
        if !self.even || per_orbit == -1.0 {
            per_orbit = cx.particles.len() as f32;
        }
        let step = 6.2831855 / if 1.0 > per_orbit { 1.0 } else { per_orbit };
        let time = cx.time;
        let throws = cx.is_pending(Attribute::PREVIOUS_POSITION);
        for i in new {
            let radius = radius.at(cx, i);
            let thickness = thickness.at(cx, i);
            let [speed_min, speed_max] = [speed_min.at(cx, i), speed_max.at(cx, i)];
            let angles = [pitch.at(cx, i), yaw.at(cx, i), roll.at(cx, i)];
            *placed = placed.wrapping_add(1);
            let jitter = jitter([cx.random.query(), cx.random.query(), cx.random.query()]);
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let at = self.transform.at(&cx.points, &time, born);
            // Without an even spread every particle draws the step its own number counts in.
            let step = if self.even { step } else { cx.random.query() * 6.2831855 };
            let (sin, cos) = (*placed as f32 * step).sin_cos();
            let ring = [radius * cos, radius * sin, radius * 0.0];
            let turned = rows(angles).map(|r| r[0] * ring[0] + r[1] * ring[1] + r[2] * ring[2]);
            let local = std::array::from_fn(|k| turned[k] + jitter[k] * thickness);
            let position = math::add(math::rotate(at.rotation, local), at.position);
            cx.particles.set_vector(Attribute::POSITION, i, position);
            let outwards = math::unit(math::sub(position, at.position));
            let speed = ((speed_max - speed_min) * cx.random.query() + speed_min) * time.previous_dt;
            if throws {
                let mut before = math::sub(position, math::scale(outwards, speed));
                if self.flat_velocity {
                    before[2] = position[2];
                }
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, before);
            }
        }
    }
}
