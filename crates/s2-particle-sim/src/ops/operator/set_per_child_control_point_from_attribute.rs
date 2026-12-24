// Puts a value of a particle into a control point of each child: a vector as the position, a number as one part of it.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::AttributeKind;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_SetPerChildControlPointFromAttribute",
    list: List::Operators,
    engine: &[0x1E23E0, 0x1E2330],
    notes: &[],
    build,
};

struct SetPerChild {
    group: i64,
    point: i64,
    number: i64,
    increment: i64,
    first: i64,
    by_count: bool,
    field: Attribute,
    component: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let group = b.int("m_nChildGroupID")?.into();
    let point = b.int("m_nFirstControlPoint")?.into();
    let number = b.int("m_nNumControlPoints")?.into();
    let increment = b.int("m_nParticleIncrement")?.into();
    let first = b.int("m_nFirstSourcePoint")?.into();
    let by_count = b.bool("m_bNumBasedOnParticleCount")?;
    let field = b.attribute("m_nAttributeToRead")?;
    let component = b.int("m_nCPField")?.into();
    Ok(Built::operator(SetPerChild { group, point, number, increment, first, by_count, field, component }))
}

impl SetPerChild {
    /// The point's new place from the particle at `particle`; `None` when the number has no part to go to.
    fn position(&self, cx: &StepCx, particle: Option<usize>, old: Vec3) -> Option<Vec3> {
        if self.field.kind() == AttributeKind::Vector {
            return Some(particle.map_or([0.0; 3], |i| cx.particles.vector(self.field, i)));
        }
        let value = particle.map_or(0.0, |i| cx.particles.float(self.field, i));
        let mut position = old;
        // The engine also takes a fourth part, which no point has.
        match self.component {
            0..=2 => position[self.component as usize] = value,
            3 => {}
            _ => return None,
        }
        Some(position)
    }
}

impl Operator for SetPerChild {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: self.field.set() | Attribute::ID.set(), ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        if self.field == Attribute::UNUSED {
            return;
        }
        let count = cx.particles.len() as i64;
        let groups: Vec<i64> = cx.children().map(|c| i64::from(c.group())).collect();
        let limit = if self.by_count { count } else { self.number };
        // Only 0 ends it: the engine goes on with a negative number.
        let mut remaining = (count - self.first).min(groups.len() as i64).min(limit);
        let mut from = self.first;
        for (k, group) in groups.into_iter().enumerate() {
            if group != self.group || remaining == 0 {
                continue;
            }
            let particle = usize::try_from(from).ok().filter(|&i| i < cx.particles.lanes());
            if let Ok(point) = usize::try_from(self.point) {
                let old = cx.children().nth(k).map_or([0.0; 3], |c| c.points().get(point).position);
                if let Some(position) = self.position(cx, particle, old) {
                    cx.place_child_point(k, point, position);
                }
            }
            remaining -= 1;
            from = from.wrapping_add(self.increment);
        }
    }
}
