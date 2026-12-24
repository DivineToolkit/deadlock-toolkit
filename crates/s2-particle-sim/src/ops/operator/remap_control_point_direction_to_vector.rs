// Writes a control point's forward axis, scaled, into a vector of every particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RemapControlPointDirectionToVector", list: List::Operators, engine: &[0x201DB0], notes: &[], build };

struct Direction {
    field: Attribute,
    scale: f32,
    point: usize,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let scale = b.float("m_flScale")?;
    let number = b.int("m_nControlPointNumber")?;
    let point = usize::try_from(number).map_err(|_| BuildError(Reason::Field { field: format!("m_nControlPointNumber = {number}") }))?;
    Ok(Built::operator(Direction { field, scale, point }))
}

impl Operator for Direction {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let value = math::scale(cx.points.get(self.point).forward, self.scale);
        for i in 0..cx.particles.lanes() {
            cx.particles.set_vector(self.field, i, value);
        }
    }
}
