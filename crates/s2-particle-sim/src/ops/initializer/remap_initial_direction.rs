// Turns each new particle's direction from a transform into a vector.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_RemapInitialDirectionToTransformToVector",
    list: List::Initializers,
    engine: &[0x162F70, 0x1631F0, 0x365540],
    notes: &[
        Note::Rounding("the sine and cosine of the turn come from another maths library than the game's"),
        Note::Rounding("in groups of four the game makes directions unit length with the processor's approximate root"),
    ],
    build,
};

struct Direction {
    transform: TransformValue,
    field: Attribute,
    scale: f32,
    turn: [Vec3; 3],
    normalize: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let transform = b.transform("m_TransformInput")?;
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::initializer(Direction {
        transform,
        field,
        scale: b.float("m_flScale")?,
        turn: turn(b.vector("m_vecOffsetAxis")?, b.float("m_flOffsetRot")?),
        normalize: b.bool("m_bNormalize")?,
    }))
}

/// The rows of the turn by `degrees` about `axis`, which the engine takes as it is (`365540`).
fn turn([x, y, z]: Vec3, degrees: f32) -> [Vec3; 3] {
    let angle = degrees * 0.017453292;
    let (s, c) = (angle.sin(), angle.cos());
    let t = 1.0 - c;
    let diagonal = |a: f32| (1.0 - a * a) * c + a * a;
    [
        [diagonal(x), (y * x) * t - s * z, (z * x) * t + s * y],
        [(y * x) * t + s * z, diagonal(y), (y * z) * t - s * x],
        [(z * x) * t - s * y, (y * z) * t + s * x, diagonal(z)],
    ]
}

fn turned(rows: &[Vec3; 3], d: Vec3) -> Vec3 {
    rows.map(|r| (d[0] * r[0] + r[1] * d[1]) + r[2] * d[2])
}

impl Direction {
    fn alone(&self, d: Vec3) -> Vec3 {
        let mut v = turned(&self.turn, d);
        if self.normalize {
            v = math::unit(v);
        }
        math::scale(v, self.scale)
    }

    /// Without normalizing, a group divides by the step before.
    fn in_group(&self, d: Vec3, previous_dt: f32, r: Reciprocal) -> Vec3 {
        let mut v = turned(&self.turn, d);
        if !self.normalize {
            return math::scale(v, self.scale / previous_dt.max(1e-20));
        }
        v[2] += f32::EPSILON;
        let inverse = r.refined_root((v[0] * v[0] + v[1] * v[1]) + v[2] * v[2]);
        v.map(|c| (c * inverse) * self.scale)
    }

    fn centre(&self, cx: &StepCx) -> Vec3 {
        self.transform.at(&cx.points, &cx.time, cx.time.current).position
    }
}

impl Initializer for Direction {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let origin = self.centre(cx);
        for i in new {
            let d = math::sub(cx.particles.vector(Attribute::POSITION, i), origin);
            cx.particles.set_vector(self.field, i, self.alone(d));
        }
    }

    // The group form ignores the range and writes every particle of the system, old ones too (`1633C0`).
    fn run_groups(&self, _: &mut (), cx: &mut StepCx, _: Range<usize>) {
        let origin = self.centre(cx);
        for i in 0..cx.particles.len() {
            let d = math::sub(cx.particles.vector(Attribute::POSITION, i), origin);
            cx.particles.set_vector(self.field, i, self.in_group(d, cx.time.previous_dt, cx.reciprocal));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direction(scale: f32, turn: [Vec3; 3], normalize: bool) -> Direction {
        Direction { transform: TransformValue::Identity, field: Attribute::NORMAL, scale, turn, normalize }
    }

    fn near(a: Vec3, b: Vec3) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
    }

    // 365540
    #[test]
    fn the_turn_is_about_the_axis_as_it_stands() {
        near(turned(&turn([0.0, 0.0, 1.0], 90.0), [1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
        near(turned(&turn([1.0, 0.0, 0.0], 90.0), [0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
        // No axis leaves only the cosine.
        near(turned(&turn([0.0; 3], 60.0), [2.0, 4.0, 6.0]), [1.0, 2.0, 3.0]);
        assert_eq!(turned(&turn([0.0; 3], 0.0), [2.0, 4.0, 6.0]), [2.0, 4.0, 6.0]);
    }

    // 163070, 1633C0, 163520
    #[test]
    fn a_group_divides_by_the_step_before_unless_it_normalizes() {
        let still = turn([0.0; 3], 0.0);
        let plain = direction(2.0, still, false);
        assert_eq!(plain.alone([3.0, 4.0, 0.0]), [6.0, 8.0, 0.0]);
        near(plain.in_group([3.0, 4.0, 0.0], 0.05, Reciprocal::Exact), [120.0, 160.0, 0.0]);
        let unit = direction(10.0, still, true);
        near(unit.alone([3.0, 4.0, 0.0]), [6.0, 8.0, 0.0]);
        near(unit.in_group([3.0, 4.0, 0.0], 0.05, Reciprocal::Approximate), [6.0, 8.0, 0.0]);
        // No direction stays none alone, and points up in a group.
        assert_eq!(unit.alone([0.0; 3]), [0.0; 3]);
        near(unit.in_group([0.0; 3], 0.05, Reciprocal::Exact), [0.0, 0.0, 10.0]);
    }
}
