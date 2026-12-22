// Writes the turned direction from a control point to each particle into a vector of it.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RemapDirectionToCPToVector",
    list: List::Operators,
    engine: &[0x201180, 0x201160, 0x365540],
    notes: &[Note::Rounding("the game takes lengths with the processor's approximate reciprocal square root")],
    build,
};

struct Direction {
    point: usize,
    field: Attribute,
    scale: f32,
    turn: [Vec3; 3],
    normalize: bool,
    /// A number of each particle for how far the vector moves towards the direction.
    weight: Option<Attribute>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = b.int("m_nCP")?.clamp(0, 63) as usize;
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let scale = b.float("m_flScale")?;
    let turn = turn(b.vector("m_vecOffsetAxis")?, b.float("m_flOffsetRot")?);
    let normalize = b.bool("m_bNormalize")?;
    let weight = b.attribute_or("m_nFieldStrength", Attribute::UNUSED)?;
    let weight = (weight != Attribute::UNUSED).then_some(weight);
    Ok(Built::operator(Direction { point, field, scale, turn, normalize, weight }))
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

impl Direction {
    fn direction(&self, d: Vec3, previous_dt: f32, r: Reciprocal) -> Vec3 {
        let v = self.turn.map(|row| (row[0] * d[0] + row[1] * d[1]) + row[2] * d[2]);
        if !self.normalize {
            return math::scale(v, self.scale / previous_dt.max(1e-20));
        }
        let square = v[2] * v[2] + (v[1] * v[1] + v[0] * v[0]);
        let inverse = r.root(if square < f32::MIN_POSITIVE { f32::EPSILON } else { square });
        v.map(|c| (inverse * c) * self.scale)
    }
}

impl Operator for Direction {
    type State = ();

    fn access(&self) -> Access {
        let weight = self.weight.map_or(AttributeSet::EMPTY, Attribute::set);
        Access { reads: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | weight, writes: self.field.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let centre = cx.points.get(self.point).position;
        for i in 0..cx.particles.lanes() {
            let d = math::sub(cx.particles.vector(Attribute::POSITION, i), centre);
            let mut v = self.direction(d, cx.time.previous_dt, cx.reciprocal);
            if let Some(weight) = self.weight {
                let part = math::saturate(cx.particles.float(weight, i));
                let current = cx.particles.vector(self.field, i);
                v = std::array::from_fn(|k| (v[k] - current[k]) * part + current[k]);
            }
            cx.particles.set_vector(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Reciprocal = Reciprocal::Exact;

    fn op(normalize: bool, degrees: f32) -> Direction {
        Direction { point: 0, field: Attribute::NORMAL, scale: 2.0, turn: turn([0.0, 0.0, 1.0], degrees), normalize, weight: None }
    }

    fn close(a: Vec3, b: Vec3) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
    }

    // 201300 to 201400
    #[test]
    fn the_direction_is_turned_given_length_1_and_scaled() {
        close(op(true, 0.0).direction([3.0, 0.0, 4.0], 0.5, R), [1.2, 0.0, 1.6]);
        close(op(true, 90.0).direction([5.0, 0.0, 0.0], 0.5, R), [0.0, 2.0, 0.0]);
    }

    // 201485
    #[test]
    fn without_length_1_it_is_divided_by_the_step_before() {
        close(op(false, 0.0).direction([3.0, 1.0, 4.0], 0.5, R), [12.0, 4.0, 16.0]);
    }

    #[test]
    fn a_particle_at_the_point_gives_no_direction() {
        assert_eq!(op(true, 0.0).direction([0.0; 3], 0.5, R), [0.0; 3]);
    }
}
