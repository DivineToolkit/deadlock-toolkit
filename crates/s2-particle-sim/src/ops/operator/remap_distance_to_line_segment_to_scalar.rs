// Turns the distance to the line between two control points into a number.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_RemapDistanceToLineSegmentToScalar", list: List::Operators, engine: &[0x26D8E0, 0x374540, 0x374640, 0x272300], notes: &[], build };

struct Remap {
    ends: [usize; 2],
    input: [f32; 2],
    infinite: bool,
    field: Attribute,
    output: [f32; 2],
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let output = [b.float_or("m_flMinOutputValue", 0.0)?, b.float("m_flMaxOutputValue")?];
    let mut point = |field| b.int_or(field, 0).map(|p| usize::try_from(p).unwrap_or(usize::MAX));
    let ends = [point("m_nCP0")?, point("m_nCP1")?];
    let input = [b.float_or("m_flMinInputValue", 0.0)?, b.float_or("m_flMaxInputValue", 100.0)?];
    let infinite = b.bool_or("m_bInfiniteLine", false)?;
    Ok(Built::operator(Remap { ends, input, infinite, field, output }))
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    (a[1] * b[1] + a[2] * b[2]) + a[0] * b[0]
}

/// The place on the line nearest to `at`.
fn nearest([from, to]: [Vec3; 2], at: Vec3, infinite: bool, reciprocal: Reciprocal) -> Vec3 {
    let way = math::sub(to, from);
    let length = way[2] * way[2] + (way[1] * way[1] + way[0] * way[0]);
    let mut part = if length <= f32::EPSILON { 0.0 } else { reciprocal.refined(length) * (dot(at, way) - dot(from, way)) };
    if !infinite {
        part = math::saturate(part);
    }
    math::add(math::scale(way, part), from)
}

impl Remap {
    fn mapped(&self, distance: f32) -> f32 {
        let [low, high] = self.input;
        let range = if low == high { 1.0 } else { high - low };
        (self.output[1] - self.output[0]) * math::saturate((distance - low) / range) + self.output[0]
    }
}

impl Operator for Remap {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), reads: Attribute::POSITION.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let line = self.ends.map(|p| cx.points.get(p).position);
        for i in 0..cx.particles.lanes() {
            let at = cx.particles.vector(Attribute::POSITION, i);
            let away = math::sub(nearest(line, at, self.infinite, cx.reciprocal), at);
            cx.particles.set_float(self.field, i, self.mapped(dot(away, away).sqrt()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: [Vec3; 2] = [[0.0; 3], [4.0, 0.0, 0.0]];

    // 374640, 374540
    #[test]
    fn a_segment_ends_and_a_line_does_not() {
        let at = [6.0, 3.0, 0.0];
        assert_eq!(nearest(LINE, at, false, Reciprocal::Exact), [4.0, 0.0, 0.0]);
        assert_eq!(nearest(LINE, at, true, Reciprocal::Exact), [6.0, 0.0, 0.0]);
        assert_eq!(nearest([[1.0; 3]; 2], at, true, Reciprocal::Exact), [1.0; 3]);
    }

    // 26D8E0
    #[test]
    fn an_empty_range_counts_as_one_unit() {
        let mut remap = Remap { ends: [0, 1], input: [2.0, 6.0], infinite: false, field: Attribute::ALPHA, output: [10.0, 20.0] };
        assert_eq!([0.0, 4.0, 9.0].map(|d| remap.mapped(d)), [10.0, 15.0, 20.0]);
        remap.input = [2.0; 2];
        assert_eq!([1.0, 2.5, 9.0].map(|d| remap.mapped(d)), [10.0, 15.0, 20.0]);
    }
}
