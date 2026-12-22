// Writes the cross product of two vector inputs into a vector of each particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RemapCrossProductOfTwoVectorsToVector",
    list: List::Operators,
    engine: &[0x2016E0, 0x2016C0],
    notes: &[Note::Rounding("the game takes lengths with the processor's approximate reciprocal square root")],
    build,
};

struct Cross {
    first: VectorValue,
    second: VectorValue,
    field: Attribute,
    normalize: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let first = b.vector_input("m_InputVec1")?;
    let second = b.vector_input("m_InputVec2")?;
    Ok(Built::operator(Cross { first, second, field, normalize: b.bool("m_bNormalize")? }))
}

impl Cross {
    fn product(&self, a: Vec3, b: Vec3, r: Reciprocal) -> Vec3 {
        let v = math::cross(a, b);
        if !self.normalize {
            return v;
        }
        let square = v[2] * v[2] + (v[1] * v[1] + v[0] * v[0]);
        math::scale(v, r.root(if square < f32::MIN_POSITIVE { f32::EPSILON } else { square }))
    }
}

impl Operator for Cross {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let mut first = self.first.reader(cx);
        let mut second = self.second.reader(cx);
        for i in 0..cx.particles.lanes() {
            let v = self.product(first.at(cx, i), second.at(cx, i), cx.reciprocal);
            cx.particles.set_vector(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Reciprocal = Reciprocal::Exact;

    fn op(normalize: bool) -> Cross {
        Cross { first: [0.0; 3].into(), second: [0.0; 3].into(), field: Attribute::NORMAL, normalize }
    }

    // 201880 to 201900: the first crossed with the second.
    #[test]
    fn right_handed() {
        assert_eq!(op(false).product([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], R), [0.0, 0.0, 1.0]);
        assert_eq!(op(false).product([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], R), [0.0, 0.0, -1.0]);
        assert_eq!(op(false).product([2.0, 3.0, 4.0], [5.0, 6.0, 7.0], R), [-3.0, 6.0, -3.0]);
    }

    #[test]
    fn length_1_when_asked() {
        assert_eq!(op(true).product([2.0, 0.0, 0.0], [0.0, 5.0, 0.0], R), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn parallel_vectors_give_no_direction() {
        assert_eq!(op(true).product([1.0, 0.0, 0.0], [3.0, 0.0, 0.0], R), [0.0; 3]);
    }
}
