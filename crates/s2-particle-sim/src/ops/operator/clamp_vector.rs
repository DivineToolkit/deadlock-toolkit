// Holds a vector of every particle between two corners.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_ClampVector", list: List::Operators, engine: &[0x1C9A90, 0x1C9640], notes: &[], build };

struct Clamp {
    field: Attribute,
    min: VectorValue,
    max: VectorValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let min = b.vector_input("m_vecOutputMin")?;
    let max = b.vector_input("m_vecOutputMax")?;
    Ok(Built::operator(Clamp { field, min, max }))
}

/// The engine's comparisons: the upper corner wins over the lower, and what is no number stays.
fn held(v: Vec3, min: Vec3, max: Vec3, strength: f32) -> Vec3 {
    std::array::from_fn(|k| {
        let low = if min[k] > v[k] { min[k] } else { v[k] };
        let c = if max[k] < low { max[k] } else { low };
        if strength >= 1.0 {
            c
        } else {
            c * strength + v[k] * (1.0 - strength)
        }
    })
}

impl Operator for Clamp {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: self.field.set(), writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let mut min = self.min.reader(cx);
        let mut max = self.max.reader(cx);
        for i in 0..cx.particles.lanes() {
            let (low, high) = (min.at(cx, i), max.at(cx, i));
            let v = held(cx.particles.vector(self.field, i), low, high, strength);
            cx.particles.set_vector(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1801C9C2A
    #[test]
    fn each_part_is_held() {
        assert_eq!(held([-1.0, 0.5, 9.0], [0.0; 3], [1.0; 3], 1.0), [0.0, 0.5, 1.0]);
    }

    #[test]
    fn the_upper_corner_wins() {
        assert_eq!(held([0.0; 3], [5.0; 3], [2.0; 3], 1.0), [2.0; 3]);
    }

    #[test]
    fn a_weak_strength_goes_part_of_the_way() {
        assert_eq!(held([4.0; 3], [0.0; 3], [2.0; 3], 0.25), [3.5; 3]);
    }
}
