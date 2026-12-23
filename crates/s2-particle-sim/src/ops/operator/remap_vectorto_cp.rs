// Puts a control point where a vector of one particle says.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RemapVectortoCP", list: List::Operators, engine: &[0x1D2DF0, 0x1D2DD0], notes: &[], build };

struct Remap {
    point: i32,
    field: Attribute,
    particle: usize,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = b.int("m_nOutControlPointNumber")?;
    let field = b.attribute_or("m_nFieldInput", Attribute::POSITION)?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldInput = {field}") }));
    }
    let particle = b.int("m_nParticleNumber")?.max(0) as usize;
    Ok(Built::operator(Remap { point, field, particle }))
}

impl Remap {
    /// The point to move and the particle to take, if there are both.
    fn target(&self, count: usize) -> Option<(usize, usize)> {
        let point = usize::try_from(self.point).ok()?;
        (self.particle < count).then_some((point, self.particle))
    }
}

impl Operator for Remap {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: self.field.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        if let Some((point, i)) = self.target(cx.particles.len()) {
            let at = cx.particles.vector(self.field, i);
            cx.place_point(point, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remap(point: i32, particle: usize) -> Remap {
        Remap { point, field: Attribute::POSITION, particle }
    }

    // 1D2E10 to 1D2E30
    #[test]
    fn a_particle_that_is_there() {
        assert_eq!(remap(3, 0).target(1), Some((3, 0)));
        assert_eq!(remap(0, 4).target(5), Some((0, 4)));
    }

    #[test]
    fn nothing_without_the_particle() {
        assert_eq!(remap(3, 1).target(1), None);
        assert_eq!(remap(3, 0).target(0), None);
    }

    #[test]
    fn nothing_for_a_point_below_zero() {
        assert_eq!(remap(-1, 0).target(4), None);
    }
}
