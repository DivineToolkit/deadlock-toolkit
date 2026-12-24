// Puts a control point where the local player is. A world of its own, as a menu's, has none: the point is then turned as
// the world is, at the offset.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetControlPointToPlayer", list: List::PreEmission, engine: &[0x286430, 0x2862F0, 0x360E0, 0x3E9D0, 0x279700], notes: &[], build };

/// The place by which the player's radius is asked for too.
const WITH_RADIUS: i64 = 3;

struct Player {
    point: usize,
    offset: Vec3,
    /// The point and the component that take the radius.
    radius: Option<(usize, usize)>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    b.ignore(&["m_bOrientToEyes"]);
    let radius = (b.int("m_nRadiusCP")?.clamp(0, 63) as usize, usize::try_from(b.int("m_nRadiusCPField")?.min(2)).ok());
    let with_radius = b.choice("m_nPosition")? == WITH_RADIUS;
    Ok(Built::operator(Player {
        point: b.int("m_nCP1")?.clamp(0, 63) as usize,
        offset: b.vector("m_vecCP1Pos")?,
        radius: radius.1.filter(|_| with_radius).map(|component| (radius.0, component)),
    }))
}

impl Operator for Player {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        cx.place_point(self.point, self.offset);
        if let Some((point, component)) = self.radius {
            cx.place_point_component(point, component, |_| 0.0);
        }
        cx.orient_point(self.point, math::to_axes(math::IDENTITY));
    }
}
