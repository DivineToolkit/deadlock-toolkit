// Turns a vector of every particle to the next one, or to the one before.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_PointVectorAtNextParticle", list: List::Operators, engine: &[0x1CBAE0], notes: &[], build };

struct Aim {
    field: Attribute,
    part: FloatValue,
    previous: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let part = b.float_input("m_flInterpolation")?;
    let previous = b.bool("m_bPrevious")?;
    Ok(Built::operator(Aim { field, part, previous }))
}

impl Operator for Aim {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), reads: Attribute::POSITION.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let part = self.part.reader(cx);
        let count = cx.particles.len();
        let Some(last) = count.checked_sub(1) else { return };
        // The end of the line has nothing to point at and takes the vector of its neighbour.
        let (end, beside) = if self.previous { (0, 1) } else { (last, last.checked_sub(1).unwrap_or(3)) };
        for (k, i) in (0..count).filter(|&i| i != end).enumerate() {
            let to = cx.particles.vector(Attribute::POSITION, if self.previous { i - 1 } else { i + 1 });
            let way = math::unit(math::sub(to, cx.particles.vector(Attribute::POSITION, i)));
            let (now, t) = (cx.particles.vector(self.field, i), part.at(cx, k));
            cx.particles.set_vector(self.field, i, std::array::from_fn(|a| (way[a] - now[a]) * t + now[a]));
        }
        let taken = cx.particles.vector(self.field, beside);
        cx.particles.set_vector(self.field, end, taken);
    }
}
