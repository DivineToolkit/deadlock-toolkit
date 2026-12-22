// Gives each child one of this system's control points, the points in turn.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SetParentControlPointsToChildCP", list: List::PreEmission, engine: &[0x281BF0], notes: &[], build };

struct ToChildren {
    group: i64,
    point: i64,
    number: i64,
    first: i64,
    orient: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let group = b.int("m_nChildGroupID")?.into();
    let point = b.int("m_nChildControlPoint")?.into();
    let number = b.int("m_nNumControlPoints")?.into();
    let first = b.int("m_nFirstSourcePoint")?.into();
    let orient = b.bool("m_bSetOrientation")?;
    Ok(Built::operator(ToChildren { group, point, number, first, orient }))
}

impl Operator for ToChildren {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let groups: Vec<i64> = cx.children().map(|c| i64::from(c.group())).collect();
        let mut remaining = self.number.min(groups.len() as i64);
        let mut from = self.first;
        for (k, group) in groups.into_iter().enumerate() {
            // Only 0 ends it: the engine goes on with a negative number.
            if remaining == 0 {
                break;
            }
            if group != self.group {
                continue;
            }
            let source = usize::try_from(from).map_or_else(|_| ControlPoint::default(), |i| cx.points.get(i));
            if let Ok(point) = usize::try_from(self.point) {
                cx.place_child_point(k, point, source.position);
                if self.orient {
                    cx.set_child_point(k, point, source);
                }
            }
            remaining -= 1;
            from = from.saturating_add(1);
        }
    }
}
