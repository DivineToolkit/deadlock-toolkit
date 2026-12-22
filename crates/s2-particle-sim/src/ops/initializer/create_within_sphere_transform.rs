// Places new particles in a sphere round a transform and starts them moving.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_CreateWithinSphereTransform",
    list: List::Initializers,
    engine: &[0x1312F0, 0x131090],
    notes: &[Note::Rounding("the cube root and the speed exponent come from another maths library than the game's")],
    build,
};

struct Sphere {
    radius: [FloatValue; 2],
    speed: [FloatValue; 2],
    bias: VectorValue,
    bias_abs: Vec3,
    local_speed: [VectorValue; 2],
    transform: TransformValue,
    speed_exponent: f32,
    local: bool,
    output: Attribute,
    velocity: Attribute,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let sphere = Sphere {
        radius: [b.float_input("m_fRadiusMin")?, b.float_input("m_fRadiusMax")?],
        speed: [b.float_input("m_fSpeedMin")?, b.float_input("m_fSpeedMax")?],
        bias: b.vector_input("m_vecDistanceBias")?,
        local_speed: [b.vector_input("m_LocalCoordinateSystemSpeedMin")?, b.vector_input("m_LocalCoordinateSystemSpeedMax")?],
        transform: b.transform("m_TransformInput")?,
        bias_abs: b.vector("m_vecDistanceBiasAbs")?,
        speed_exponent: b.float("m_fSpeedRandExp")?,
        local: b.bool("m_bLocalCoords")?,
        output: vector(b, "m_nFieldOutput")?,
        velocity: vector_or_unused(b, "m_nFieldVelocity")?,
    };
    Ok(Built::initializer(sphere))
}

fn vector(b: &mut Build<'_>, field: &str) -> Result<Attribute, BuildError> {
    let a = b.attribute(field)?;
    if a.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("{field} = {a}") }));
    }
    Ok(a)
}

fn vector_or_unused(b: &mut Build<'_>, field: &str) -> Result<Attribute, BuildError> {
    let a = b.attribute(field)?;
    if a == Attribute::UNUSED {
        return Ok(a);
    }
    vector(b, field)
}

/// The engine's parabola for a sine and cosine (`131728`).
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

/// A direction and the cube root of an even draw, from three draws.
fn direction(r: [f32; 3]) -> (Vec3, f32) {
    let [u1, u2, u3] = r.map(|r| r * 0.9999 + 0.0001);
    let z = (u1 + u1) - 1.0;
    let p = u3.powf(0.33333334);
    let [sin, cos] = sin_cos(u2 * 6.2831855);
    let xy = (1.0 - z * z).sqrt() * p;
    ([xy * cos, xy * sin, p * z], p)
}

impl Initializer for Sphere {
    type State = ();

    fn access(&self) -> Access {
        let mut writes = self.output.set() | self.velocity.set();
        if self.output == Attribute::POSITION {
            writes |= Attribute::PREVIOUS_POSITION.set();
        }
        Access { reads: Attribute::CREATION_TIME.set(), writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let mut radius = self.radius.each_ref().map(|v| v.reader(&mut cx.random, new.start));
        let mut speed = self.speed.each_ref().map(|v| v.reader(&mut cx.random, new.start));
        let mut bias = self.bias.reader(&mut cx.random, new.start);
        let mut local_speed = self.local_speed.each_ref().map(|v| v.reader(&mut cx.random, new.start));
        let time = cx.time;
        let start = time.current - time.dt;
        let per_second = if time.dt > 0.0 { 1.0 / time.dt } else { 0.0 };
        for i in new {
            let born = cx.particles.float(Attribute::CREATION_TIME, i).max(start);
            let (mut d, p) = direction([cx.random.query(), cx.random.query(), cx.random.query()]);
            for (d, abs) in d.iter_mut().zip(self.bias_abs) {
                if abs != 0.0 {
                    *d = d.abs();
                }
            }
            let bias = bias.at(&mut cx.random, &cx.particles, i);
            d = math::unit(math::mul(d, bias));
            let now = self.transform.at(&cx.points, &time, born);
            let before = self.transform.previous(&cx.points).position;
            // The turn is skipped for an unbiased sphere, where it would change nothing but the draw.
            if self.local && (bias != [1.0; 3] || self.bias_abs != [0.0; 3]) {
                d = math::rotate(now.rotation, d);
            }
            let [min, max] = radius.each_mut().map(|r| r.at(&mut cx.random, &cx.particles, i));
            let distance = (max - min) * p + min;
            let moved = (born - start) * per_second;
            let from = now.position;
            let position: Vec3 = std::array::from_fn(|k| moved * (from[k] - before[k]) + (d[k] * distance + before[k]));
            cx.particles.set_vector(self.output, i, position);

            if self.velocity == Attribute::UNUSED || !cx.is_pending(self.velocity) {
                continue;
            }
            let [min, max] = speed.each_mut().map(|s| s.at(&mut cx.random, &cx.particles, i));
            let outward = cx.random.query().powf(self.speed_exponent) * (max - min) + min;
            let [min, max] = local_speed.each_mut().map(|s| s.at(&mut cx.random, &cx.particles, i));
            let along: Vec3 = std::array::from_fn(|k| (max[k] - min[k]) * cx.random.query() + min[k]);
            let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|axis| math::rotate(now.rotation, axis));
            let mut back: Vec3 = std::array::from_fn(|k| 0.0 - d[k] * outward - x[k] * along[0] - y[k] * along[1] - z[k] * along[2]);
            if self.velocity == Attribute::PREVIOUS_POSITION {
                back = math::scale(back, time.previous_dt);
            } else if self.output == Attribute::POSITION {
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, position);
            }
            cx.particles.set_vector(self.velocity, i, math::add(position, back));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 131728
    #[test]
    fn the_parabola_stays_near_sine_and_cosine() {
        for k in -40..=40 {
            let a = k as f32 * 0.2;
            let [s, c] = sin_cos(a);
            assert!((s - a.sin()).abs() < 0.0012 && (c - a.cos()).abs() < 0.03, "{a}: {s} {c}");
        }
    }

    // The worked example, effect 1: u1 0.5769463, u2 * 2 pi 4.4579334, u3 0.5188471.
    #[test]
    fn intermediate_values_of_the_worked_example() {
        let [s, c] = sin_cos(4.4579334);
        assert_eq!([s, c], [-0.96800935, -0.2509141]);
        let back = |u: f32| (u - 0.0001) / 0.9999;
        let (d, p) = direction([back(0.5769463), back(4.4579334 / 6.2831855), back(0.5188471)]);
        assert!((p - 0.8035504).abs() < 1e-6 && (d[2] / p - 0.15389264).abs() < 1e-5, "{d:?} {p}");
    }
}
