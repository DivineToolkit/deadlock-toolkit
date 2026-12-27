// Pulls the particles of a range of numbers to a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_LockPoints", list: List::Operators, engine: &[0x26D470], notes: &[], build };

struct Lock {
    first: i32,
    last: i32,
    point: usize,
    blend: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let first = b.int("m_nMinCol")?;
    let last = b.int("m_nMaxCol")?;
    let point = usize::try_from(b.int("m_nControlPoint")?).unwrap_or(usize::MAX);
    let blend = b.float("m_flBlendValue")?;
    // Loaded, and nothing reads them.
    b.ignore(&["m_nMinRow", "m_nMaxRow"]);
    Ok(Built::operator(Lock { first, last, point, blend }))
}

impl Operator for Lock {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: Attribute::POSITION.set(), reads: Attribute::POSITION.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let kept = (self.blend - 1.0) * strength + 1.0;
        let to = math::scale(cx.points.get(self.point).position, 1.0 - kept);
        let end = usize::try_from(self.last).map_or(0, |last| cx.particles.len().min(last + 1));
        for i in self.first.max(0) as usize..end {
            let at = cx.particles.vector(Attribute::POSITION, i);
            cx.particles.set_vector(Attribute::POSITION, i, math::add(math::scale(at, kept), to));
        }
    }
}
