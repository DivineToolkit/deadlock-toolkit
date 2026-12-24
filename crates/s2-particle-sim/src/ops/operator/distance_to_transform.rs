// Turns a particle's distance from a transform into one of its numbers.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::world::Group;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_DistanceToTransform", list: List::Operators, engine: &[0x1E97B0, 0x1E93C0, 0x1E9A00], notes: &[], build };

struct Distance {
    field: Attribute,
    transform: TransformValue,
    scale: VectorValue,
    /// Distance at the start and the end, then the values for them.
    remap: [FloatValue; 4],
    method: i64,
    /// Leaves particles outside the two distances alone.
    active_range: bool,
    additive: bool,
    sight: Option<Sight>,
}

/// The line from the transform to a particle; what it meets shortens the distance that is remapped.
struct Sight {
    ray: Ray,
    /// -1 for no limit.
    longest: f32,
    scale: f32,
}

/// The bits of what stops the line.
const SIGHT: u64 = 0x8_0080;

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let transform = b.transform("m_TransformStart")?;
    let scale = b.vector_input_or("m_vecComponentScale", [1.0; 3])?;
    let remap = [b.float_input("m_flInputMin")?, b.float_input("m_flInputMax")?, b.float_input("m_flOutputMin")?, b.float_input("m_flOutputMax")?];
    let method = b.choice("m_nSetMethod")?;
    let active_range = b.bool("m_bActiveRange")?;
    let additive = b.bool("m_bAdditive")?;
    let sight = if b.bool("m_bLOS")? {
        // The name of the group is not asked.
        let mut ray = b.ray(SIGHT, -1)?;
        ray.group = Group::None;
        Some(Sight { ray, longest: b.float("m_flMaxTraceLength")?, scale: b.float("m_flLOSScale")? })
    } else {
        b.ignore(&["m_CollisionGroupName", "m_nTraceSet", "m_flMaxTraceLength", "m_flLOSScale"]);
        None
    };
    Ok(Built::operator(Distance { field, transform, scale, remap, method, active_range, additive, sight }))
}

/// What the formula takes for one particle.
#[derive(Debug, Clone, Copy, Default)]
struct One {
    /// The squares of the distance and of the two distances of the remap.
    square: f32,
    near: f32,
    far: f32,
    output: [f32; 2],
    current: f32,
    initial: f32,
    /// What the line of sight leaves of the square.
    seen: f32,
}

impl Distance {
    fn inside(&self, p: &One) -> bool {
        !self.active_range || (p.near <= p.square && p.square <= p.far)
    }

    /// The new value; `weight` is the strength inside the range and 0 for a neighbour outside it.
    fn result(&self, p: &One, weight: f32, dt: f32) -> f32 {
        let mut output = p.output;
        if matches!(self.field, Attribute::ALPHA | Attribute::ALPHA2) {
            output = output.map(math::saturate);
        }
        let span = if p.far == p.near { 1.0 } else { p.far - p.near };
        // The remap is between the squares of the distances.
        let value = (output[1] - output[0]) * math::saturate((p.square * p.seen - p.near) / span) + output[0];
        let value = match self.method {
            1 => value * p.initial,
            2 => value + p.initial,
            3 => value * dt + p.current,
            4 => value * p.current,
            5 => value + p.current,
            _ => value,
        };
        let change = value - p.current;
        if self.additive {
            (change * weight + p.current) + p.current
        } else {
            weight * change + p.current
        }
    }
}

impl Sight {
    /// The part of the square distance that is left for particle `i` (`1EA000`).
    fn along(&self, cx: &StepCx, centre: Vec3, i: usize, square: f32) -> f32 {
        let mut end = cx.particles.vector(Attribute::POSITION, i);
        // The limit is held against the square, and shortens the way from the origin.
        if self.longest != -1.0 && self.longest < square {
            let all = end[2] * end[2] + (end[1] * end[1] + end[0] * end[0]);
            let by = cx.reciprocal.root(all.max(f32::MIN_POSITIVE));
            end = math::add(math::scale(math::scale(end, by), self.longest), centre);
        }
        let part = cx.trace(&Ray { start: centre, end, ..self.ray }).fraction;
        if part != 1.0 {
            part * self.scale
        } else {
            1.0
        }
    }
}

impl Operator for Distance {
    type State = ();

    fn access(&self) -> Access {
        let initial = if matches!(self.method, 1 | 2) { self.field.set() } else { AttributeSet::EMPTY };
        Access { reads: Attribute::POSITION.set(), writes: self.field.set(), initial, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let centre = self.transform.at(&cx.points, &cx.time, cx.time.current).position;
        let mut scale = self.scale.reader(cx);
        let [near, far, low, high] = self.remap.each_ref().map(|v| v.reader(cx));
        for first in (0..cx.particles.lanes()).step_by(4) {
            let four: [One; 4] = std::array::from_fn(|k| {
                let i = first + k;
                let d = math::mul(math::sub(cx.particles.vector(Attribute::POSITION, i), centre), scale.at(cx, i));
                let (near, far) = (near.at(cx, i), far.at(cx, i));
                One {
                    square: d[2] * d[2] + (d[1] * d[1] + d[0] * d[0]),
                    near: near * near,
                    far: far * far,
                    output: [low.at(cx, i), high.at(cx, i)],
                    current: cx.particles.float(self.field, i),
                    initial: if matches!(self.method, 1 | 2) { cx.particles.initial_float(self.field, i) } else { 0.0 },
                    seen: 1.0,
                }
            });
            // Four neighbours are written together once one of them is in range.
            if !four.iter().any(|p| self.inside(p)) {
                continue;
            }
            let mut four = four;
            if let Some(sight) = &self.sight {
                for (k, p) in four.iter_mut().enumerate() {
                    if self.inside(p) {
                        p.seen = sight.along(cx, centre, first + k, p.square);
                    }
                }
            }
            for (k, p) in four.iter().enumerate() {
                let weight = if self.inside(p) { strength } else { 0.0 };
                cx.particles.set_float(self.field, first + k, self.result(p, weight, cx.time.dt));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(method: i64, additive: bool) -> Distance {
        Distance {
            field: Attribute::RADIUS,
            transform: TransformValue::Identity,
            scale: [1.0; 3].into(),
            remap: [0.0.into(), 0.0.into(), 0.0.into(), 0.0.into()],
            method,
            active_range: true,
            additive,
            sight: None,
        }
    }

    /// Between distances of 1 and 3, giving 10 to 90.
    fn one(square: f32) -> One {
        One { square, near: 1.0, far: 9.0, output: [10.0, 90.0], current: 2.0, initial: 3.0, seen: 1.0 }
    }

    // 1EA283 to 1EA2C1: the part between the two is one of the squares.
    #[test]
    fn remaps_between_the_squared_distances() {
        let at = |square| op(0, false).result(&one(square), 1.0, 0.1);
        assert_eq!([at(0.0), at(1.0), at(3.0), at(5.0), at(9.0), at(100.0)], [10.0, 10.0, 30.0, 50.0, 90.0, 90.0]);
        let flat = One { far: 1.0, ..one(1.5) };
        assert_eq!(op(0, false).result(&flat, 1.0, 0.1), 50.0);
    }

    // 1EA2D1 to 1EA300: the distance squared 3 gives 30.
    #[test]
    fn each_method() {
        let all = [0, 1, 2, 3, 4, 5].map(|m| op(m, false).result(&one(3.0), 1.0, 0.5));
        assert_eq!(all, [30.0, 90.0, 33.0, 17.0, 60.0, 32.0]);
    }

    // 1EA303 to 1EA332
    #[test]
    fn a_neighbour_outside_the_range_is_still_written() {
        assert!(op(0, false).inside(&one(9.0)) && !op(0, false).inside(&one(9.5)));
        assert_eq!(op(0, false).result(&one(9.5), 0.0, 0.1), 2.0);
        // Adding doubles what it has.
        assert_eq!(op(0, true).result(&one(9.5), 0.0, 0.1), 4.0);
        assert_eq!(op(0, true).result(&one(3.0), 0.5, 0.1), 18.0);
    }

    #[test]
    fn the_alphas_clamp_the_two_values() {
        let alpha = Distance { field: Attribute::ALPHA, ..op(0, false) };
        assert_eq!(alpha.result(&one(5.0), 1.0, 0.1), 1.0);
    }
}
