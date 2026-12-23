// Puts one control point of each child where a particle of this system is, a particle for each.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SetPerChildControlPoint", list: List::Operators, engine: &[0x1E1300], notes: &[], build };

struct SetPerChild {
    group: i64,
    point: i64,
    number: i64,
    increment: FloatValue,
    source: FloatValue,
    orient: bool,
    field: Attribute,
    by_count: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let group = b.int("m_nChildGroupID")?.into();
    let point = b.int("m_nFirstControlPoint")?.into();
    let number = b.int("m_nNumControlPoints")?.into();
    let increment = b.float_input("m_nParticleIncrement")?;
    let source = b.float_input("m_nFirstSourcePoint")?;
    let orient = b.bool("m_bSetOrientation")?;
    let field = b.attribute("m_nOrientationField")?;
    let by_count = b.bool("m_bNumBasedOnParticleCount")?;
    Ok(Built::operator(SetPerChild { group, point, number, increment, source, orient, field, by_count }))
}

impl SetPerChild {
    /// The way the point of the particle at `place` is turned, if it is.
    fn forward(&self, cx: &StepCx, place: Option<usize>, position: Vec3) -> Option<Vec3> {
        let vector = |a| place.map_or([0.0; 3], |i| cx.particles.vector(a, i));
        if self.orient {
            let way = math::unit(math::sub(position, vector(Attribute::PREVIOUS_POSITION)));
            return (way != [0.0; 3]).then_some(way);
        }
        (self.field != Attribute::UNUSED).then(|| {
            let way = math::unit(vector(self.field));
            // `123930` takes +Z for no direction.
            if way == [0.0; 3] {
                [0.0, 0.0, 1.0]
            } else {
                way
            }
        })
    }
}

impl Operator for SetPerChild {
    type State = ();

    fn access(&self) -> Access {
        let mut reads = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | Attribute::ID.set();
        if self.field != Attribute::UNUSED {
            reads |= self.field.set();
        }
        Access { reads, ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let count = i32::try_from(cx.particles.len()).unwrap_or(i32::MAX);
        let source = self.source.reader(cx);
        let mut from = math::truncate(source.at(cx, 0));
        let increment = self.increment.reader(cx);
        let step = math::truncate(increment.at(cx, 0));
        let groups: Vec<i64> = cx.children().map(|c| i64::from(c.group())).collect();
        let limit = if self.by_count { i64::from(count) } else { self.number };
        // Only 0 ends it: the engine goes on with a negative number.
        let mut remaining = i64::from(count.wrapping_sub(from)).min(groups.len() as i64).min(limit);
        for (k, group) in groups.into_iter().enumerate() {
            if remaining == 0 {
                break;
            }
            if group != self.group {
                continue;
            }
            // Blocks of four are found by dividing towards 0; before the first the engine reads memory
            // that is not the particles', here it is 0.
            let place = usize::try_from(from / 4 * 4 + (from & 3)).ok().filter(|&i| i < cx.particles.len());
            let position = place.map_or([0.0; 3], |i| cx.particles.vector(Attribute::POSITION, i));
            if let Ok(point) = usize::try_from(self.point) {
                if cx.place_child_point(k, point, position) {
                    if let Some(forward) = self.forward(cx, place, position) {
                        let (left, up) = math::basis(forward);
                        cx.set_child_point(k, point, ControlPoint { position, forward, left, up });
                    }
                }
            }
            remaining -= 1;
            let way = if step < 0 { -1 } else { 1 };
            let moved = step.unsigned_abs().checked_rem(count.unsigned_abs()).unwrap_or(0);
            from = from.wrapping_add(way * i32::try_from(moved).unwrap_or(0));
            if from < 0 {
                from = from.wrapping_add(count);
            }
        }
    }
}
