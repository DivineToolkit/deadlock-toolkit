// Puts a vector together from a constant, control point positions and two other vectors.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_CalculateVectorAttribute",
    list: List::Operators,
    engine: &[0x26F2C0, 0x26F190, 0x277B00, 0x277D00, 0x277F60, 0x278120, 0x278270, 0x278430],
    notes: &[Note::Rounding("the game makes a normal unit length with the processor's approximate root")],
    build,
};

struct Calculate {
    start: Vec3,
    /// Control points and how much of their positions is added.
    points: [(i32, f32); 2],
    /// Vector attributes and how much of them is added.
    inputs: [(Attribute, f32); 2],
    output: Attribute,
    scale: Vec3,
}

fn vector(b: &mut Build<'_>, field: &str) -> Result<Attribute, BuildError> {
    let a = b.attribute(field)?;
    if a.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("{field} = {a}") }));
    }
    Ok(a)
}

fn point(b: &mut Build<'_>, field: &str) -> Result<i32, BuildError> {
    b.object(field, |o| {
        // The offset is not looked at.
        o.ignore(&["m_vOffsetFromControlPoint", "m_bOffsetInLocalSpace"]);
        o.int_or("m_controlPointNameString", 0)
    })
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let points = [
        (point(b, "m_nControlPointInput1")?, b.float("m_flControlPointScale1")?),
        (point(b, "m_nControlPointInput2")?, b.float_or("m_flControlPointScale2", 0.0)?),
    ];
    let mut inputs = [(Attribute::POSITION, 0.0); 2];
    for (input, (field, scale)) in inputs.iter_mut().zip([("m_nFieldInput1", "m_flInputScale1"), ("m_nFieldInput2", "m_flInputScale2")]) {
        input.1 = b.float(scale)?;
        // An input that is not taken may name any attribute.
        if input.1 == 0.0 {
            b.ignore(&[field]);
        } else {
            input.0 = vector(b, field)?;
        }
    }
    Ok(Built::operator(Calculate {
        start: b.vector("m_vStartValue")?,
        points,
        inputs,
        output: vector(b, "m_nFieldOutput")?,
        scale: b.vector("m_vFinalOutputScale")?,
    }))
}

impl Calculate {
    /// What every particle starts from. The second point is only taken when the first one is named (`26F3BF`).
    fn base(&self, at: impl Fn(usize) -> Vec3) -> Vec3 {
        let [first, second] = self.points;
        let named = first.0 >= 0;
        let mut v = self.start;
        for (point, part) in [first, second] {
            if let Some(index) = usize::try_from(point).ok().filter(|_| named && part != 0.0) {
                v = math::add(v, math::scale(at(index), part));
            }
        }
        v
    }

    /// The result for a particle whose inputs are `values`.
    fn value(&self, base: Vec3, values: [Vec3; 2], reciprocal: Reciprocal) -> Vec3 {
        let mut v = base;
        for ((_, part), value) in self.inputs.into_iter().zip(values) {
            if part != 0.0 {
                v = math::add(v, math::scale(value, part));
            }
        }
        let v = math::mul(v, self.scale);
        // A normal is given length 1; no direction stays none.
        if self.output != Attribute::NORMAL {
            return v;
        }
        let mut square = v[2] * v[2] + (v[1] * v[1] + v[0] * v[0]);
        if square.abs() < f32::MIN_POSITIVE {
            square = f32::from_bits(square.to_bits() | f32::EPSILON.to_bits());
        }
        math::scale(v, reciprocal.root(square))
    }
}

impl Operator for Calculate {
    type State = ();

    fn access(&self) -> Access {
        let reads = self.inputs.iter().filter(|i| i.1 != 0.0).fold(AttributeSet::EMPTY, |set, i| set.with(i.0));
        Access { reads, writes: self.output.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let base = self.base(|i| cx.points.get(i).position);
        for i in 0..cx.particles.lanes() {
            let values = self.inputs.map(|(a, _)| cx.particles.vector(a, i));
            let v = self.value(base, values, cx.reciprocal);
            cx.particles.set_vector(self.output, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(output: Attribute, points: [(i32, f32); 2], parts: [f32; 2]) -> Calculate {
        Calculate {
            start: [1.0, 2.0, 3.0],
            points,
            inputs: [(Attribute::POSITION, parts[0]), (Attribute::PREVIOUS_POSITION, parts[1])],
            output,
            scale: [2.0, 1.0, -1.0],
        }
    }

    const POINTS: [[f32; 3]; 2] = [[10.0, 20.0, 30.0], [100.0, 0.0, 0.0]];

    // 26F33E to 26F471
    #[test]
    fn the_points_are_added_by_their_parts() {
        let base = |points| op(Attribute::TINT, points, [0.0; 2]).base(|i| POINTS[i]);
        assert_eq!(base([(0, -1.0), (1, 0.5)]), [41.0, -18.0, -27.0]);
        assert_eq!(base([(0, 0.0), (1, 0.5)]), [51.0, 2.0, 3.0]);
        // Without the first point named neither is taken.
        assert_eq!(base([(-1, -1.0), (1, 0.5)]), [1.0, 2.0, 3.0]);
    }

    // 277B00
    #[test]
    fn the_inputs_are_added_before_the_last_scale() {
        let o = op(Attribute::TINT, [(0, 0.0); 2], [2.0, -1.0]);
        assert_eq!(o.value(o.start, [[1.0, 1.0, 1.0], [3.0, 0.0, 1.0]], Reciprocal::Exact), [0.0, 4.0, -4.0]);
        let none = op(Attribute::TINT, [(0, 0.0); 2], [0.0; 2]);
        assert_eq!(none.value(none.start, [[9.0; 3], [9.0; 3]], Reciprocal::Exact), [2.0, 2.0, -3.0]);
    }

    // 277F60
    #[test]
    fn a_normal_gets_length_1_after_the_scale() {
        let o = op(Attribute::NORMAL, [(0, 0.0); 2], [0.0; 2]);
        assert_eq!(o.value([0.0, 3.0, -4.0], [[0.0; 3]; 2], Reciprocal::Exact).map(|v| (v * 1e4).round()), [0.0, 6000.0, 8000.0]);
        assert_eq!(o.value([0.0; 3], [[0.0; 3]; 2], Reciprocal::Exact), [0.0; 3]);
    }
}
