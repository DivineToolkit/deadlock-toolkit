// Places new particles in a sphere round a transform and starts them moving.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_CreateWithinSphereTransform",
    list: List::Initializers,
    engine: &[0x1312F0, 0x132420, 0x131090, 0x1310C0],
    notes: &[
        Note::Rounding("the cube root and the speed exponent come from another maths library than the game's"),
        Note::Rounding("in groups of four the game makes directions unit length with an approximate root"),
    ],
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
        speed_exponent: b.float("m_fSpeedRandExp")?.clamp(-255.0, 255.0),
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

/// A point in the unit ball for each of four neighbours: all are drawn again until the last one is inside (`132951`).
fn inside(cx: &mut StepCx) -> [Vec3; 4] {
    let mut points = [[0.0; 3]; 4];
    let mut outside = [true; 4];
    let mut again = false;
    while outside.contains(&true) {
        for axis in 0..3 {
            for ((p, r), out) in points.iter_mut().zip(cx.random.four()).zip(outside) {
                if out {
                    p[axis] = r * 2.0 - 1.0;
                }
            }
        }
        // A point on the surface only passes the first time.
        outside = points.map(|[x, y, z]| (y * y + x * x) + z * z).map(|v| v > 1.0 || (again && v == 1.0));
        again = true;
    }
    points
}

/// `v` to the power of a whole number of quarters (`374410`).
fn quarter_power(v: f32, quarters: i32, reciprocal: Reciprocal) -> f32 {
    let n = quarters.unsigned_abs();
    let root = v.sqrt();
    let mut out = if n & 1 != 0 { root.sqrt() } else { 1.0 };
    if n & 2 != 0 {
        out *= root;
    }
    let (mut left, mut square) = (n >> 2, v);
    while left != 0 {
        if left & 1 != 0 {
            out *= square;
        }
        left >>= 1;
        square *= square;
    }
    if quarters >= 0 {
        return out;
    }
    reciprocal.of(if out < f32::MIN_POSITIVE { f32::EPSILON } else { out })
}

impl Sphere {
    fn sets_velocity(&self, cx: &StepCx) -> bool {
        self.velocity != Attribute::UNUSED && cx.is_pending(self.velocity)
    }

    /// Writes where the particle was a moment ago, or its velocity against the direction it moves in.
    fn set_velocity(&self, cx: &mut StepCx, i: usize, position: Vec3, mut back: Vec3) {
        if self.velocity == Attribute::PREVIOUS_POSITION {
            back = math::scale(back, cx.time.previous_dt);
        } else if self.output == Attribute::POSITION {
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, position);
        }
        cx.particles.set_vector(self.velocity, i, math::add(position, back));
    }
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
        // The engine sets these up to the last particle, however few are new.
        let radius = self.radius.each_ref().map(|v| v.reader(cx, new.start..usize::MAX));
        let speed = self.speed.each_ref().map(|v| v.reader(cx, new.start..usize::MAX));
        let mut bias = self.bias.reader(cx, new.start);
        let mut local_speed = self.local_speed.each_ref().map(|v| v.reader(cx, new.start));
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
            let bias = bias.at(cx, i);
            d = math::unit(math::mul(d, bias));
            let now = self.transform.at(&cx.points, &time, born);
            let before = self.transform.previous(&cx.points).position;
            // The turn is skipped for an unbiased sphere, where it would change nothing but the draw.
            if self.local && (bias != [1.0; 3] || self.bias_abs != [0.0; 3]) {
                d = math::rotate(now.rotation, d);
            }
            let [min, max] = radius.each_ref().map(|r| r.at(cx, i));
            let distance = (max - min) * p + min;
            let moved = (born - start) * per_second;
            let from = now.position;
            let position: Vec3 = std::array::from_fn(|k| moved * (from[k] - before[k]) + (d[k] * distance + before[k]));
            cx.particles.set_vector(self.output, i, position);

            if !self.sets_velocity(cx) {
                continue;
            }
            let [min, max] = speed.each_ref().map(|s| s.at(cx, i));
            let outward = cx.random.query().powf(self.speed_exponent) * (max - min) + min;
            let [min, max] = local_speed.each_mut().map(|s| s.at(cx, i));
            let along: Vec3 = std::array::from_fn(|k| (max[k] - min[k]) * cx.random.query() + min[k]);
            let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|axis| math::rotate(now.rotation, axis));
            let back: Vec3 = std::array::from_fn(|k| 0.0 - d[k] * outward - x[k] * along[0] - y[k] * along[1] - z[k] * along[2]);
            self.set_velocity(cx, i, position, back);
        }
    }

    // Other draws than one by one, and another direction and distance made of them.
    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        let first = groups.start * 4;
        let radius = self.radius.each_ref().map(|v| v.reader(cx, first..usize::MAX));
        let speed = self.speed.each_ref().map(|v| v.reader(cx, first..usize::MAX));
        let mut bias = self.bias.reader(cx, first);
        let mut local_speed = self.local_speed.each_ref().map(|v| v.reader(cx, first));
        let time = cx.time;
        let start = time.current - time.dt;
        let per_second = if time.dt > 0.0 { 1.0 / time.dt } else { 0.0 };
        let quarters = truncate(self.speed_exponent * 4.0);
        let now = self.transform.at(&cx.points, &time, time.current).position;
        let before = self.transform.previous(&cx.points).position;
        let sets_velocity = self.sets_velocity(cx);
        for group in groups {
            let lanes: [usize; 4] = std::array::from_fn(|k| group * 4 + k);
            let biases = lanes.map(|i| bias.at(cx, i));
            let points = inside(cx);
            let born = lanes.map(|i| cx.particles.float(Attribute::CREATION_TIME, i));
            let rotations = born.map(|t| self.transform.at(&cx.points, &time, t).rotation);
            let mut directions = [[0.0; 3]; 4];
            let mut positions = [[0.0; 3]; 4];
            for (k, i) in lanes.into_iter().enumerate() {
                let p = points[k];
                let length = ((p[2] * p[2] + p[1] * p[1]) + p[0] * p[0]).sqrt();
                let turned = std::array::from_fn(|a| if self.bias_abs[a] > 0.0 { p[a].abs() } else { p[a] });
                let d = math::unit(math::mul(turned, biases[k]));
                let d = if self.local { math::rotate(rotations[k], d) } else { d };
                let [min, max] = radius.each_ref().map(|r| r.at(cx, i));
                let distance = length * (max - min) + min;
                // Not held inside the step, unlike one by one.
                let moved = (born[k] - start) * per_second;
                let position: Vec3 = std::array::from_fn(|a| (now[a] - before[a]) * moved + (d[a] * distance + before[a]));
                cx.particles.set_vector(self.output, i, position);
                (directions[k], positions[k]) = (d, position);
            }
            if !sets_velocity {
                continue;
            }
            let r = cx.random.four();
            let [min, max] = local_speed.each_mut().map(|s| lanes.map(|i| s.at(cx, i)));
            let along = [(); 3].map(|()| cx.random.four());
            for (k, i) in lanes.into_iter().enumerate() {
                let [slow, fast] = speed.each_ref().map(|s| s.at(cx, i));
                let outward = quarter_power(r[k], quarters, cx.reciprocal) * (fast - slow) + slow;
                let along = std::array::from_fn(|a| (max[k][a] - min[k][a]) * along[a][k] + min[k][a]);
                let velocity = math::add(math::scale(directions[k], outward), math::rotate(rotations[k], along));
                self.set_velocity(cx, i, positions[k], math::scale(velocity, -1.0));
            }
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

    // 374410
    #[test]
    fn powers_go_by_quarters() {
        let p = |v, quarters| quarter_power(v, quarters, Reciprocal::Exact);
        assert_eq!([0, 1, 2, 3, 4, 8, 20].map(|q| p(0.0625, q)), [1.0, 0.5, 0.25, 0.125, 0.0625, 0.00390625, 9.536_743e-7]);
        assert_eq!([p(0.0625, -2), p(0.0, 4), p(0.0, -4)], [4.0, 0.0, 8_388_608.0]);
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
