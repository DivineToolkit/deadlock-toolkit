// Kills or changes a new particle that is too close to another one.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_DistanceToNeighborCull", list: List::Initializers, engine: &[0x159390, 0x159240], notes: &[], build };

struct Cull {
    distance: FloatValue,
    include_radii: bool,
    overlap: FloatValue,
    /// Without one the particle dies.
    field: Option<Attribute>,
    modify: FloatValue,
    method: i64,
    use_neighbor: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let distance = b.float_input("m_flDistance")?;
    let include_radii = b.bool("m_bIncludeRadii")?;
    let overlap = b.float_input("m_flLifespanOverlap")?;
    let field = b.attribute("m_nFieldModify")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldModify = {field}") }));
    }
    let modify = b.float_input("m_flModify")?;
    let method = b.choice("m_nSetMethod")?;
    let use_neighbor = b.bool("m_bUseNeighbor")?;
    // The unused attribute stands for the kill.
    let field = Some(field).filter(|a| a.name() != "UNUSED");
    Ok(Built::initializer(Cull { distance, include_radii, overlap, field, modify, method, use_neighbor }))
}

impl Cull {
    /// The newest particle in reach. `until` is the part of its life after which a neighbour does not count.
    fn neighbor(&self, cx: &StepCx, i: usize, reach: f32, until: f32) -> Option<usize> {
        let p = &cx.particles;
        let at = p.vector(Attribute::POSITION, i);
        (0..p.len()).rev().filter(|&j| j != i).find(|&j| {
            let life = p.float(Attribute::LIFETIME, j);
            if life <= 0.0 {
                return false;
            }
            if until < 1.0 && (cx.time.current - p.float(Attribute::CREATION_TIME, j)) / life > until {
                return false;
            }
            let [x, y, z] = math::sub(at, p.vector(Attribute::POSITION, j));
            let radii = if self.include_radii { p.float(Attribute::RADIUS, j) + p.float(Attribute::RADIUS, i) } else { 0.0 };
            reach > ((y * y + x * x) + z * z) - radii * radii
        })
    }

    fn result(&self, value: f32, old: f32, dt: f32) -> f32 {
        match self.method {
            1 | 4 => value * old,
            2 | 5 => value + old,
            3 => value * dt + old,
            _ => value,
        }
    }
}

impl Initializer for Cull {
    type State = ();

    fn access(&self) -> Access {
        let reads = [Attribute::POSITION, Attribute::RADIUS, Attribute::LIFETIME, Attribute::CREATION_TIME];
        let reads = reads.iter().fold(AttributeSet::default(), |all, a| all | a.set());
        Access { writes: self.field.map_or(Attribute::LIFETIME.set(), |a| Attribute::LIFETIME.set() | a.set()), reads, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let distance = self.distance.reader_of_all(cx);
        let overlap = self.overlap.reader_of_all(cx);
        let modify = self.modify.reader_of_all(cx);
        // The values to set are handed out as they are needed.
        let mut next = new.start;
        for i in new {
            let (reach, until) = (distance.at(cx, i), 1.0 - overlap.at(cx, i));
            if cx.particles.float(Attribute::LIFETIME, i) <= 0.0 {
                continue;
            }
            let Some(j) = self.neighbor(cx, i, reach * reach, until) else { continue };
            let Some(field) = self.field else {
                cx.particles.set_float(Attribute::LIFETIME, i, -1.0);
                continue;
            };
            let value = modify.at(cx, next);
            next += 1;
            let old = cx.particles.float(field, if self.use_neighbor { j } else { i });
            cx.particles.set_float(field, i, self.result(value, old, cx.time.dt));
        }
    }
}
