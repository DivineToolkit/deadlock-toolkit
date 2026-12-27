// Gives new particles the scale of a control point's object as their radius.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_RadiusFromCPObject",
    list: List::Initializers,
    engine: &[0x164340, 0x1643D0, 0x1240B0, 0x1242A0],
    // The game's own code only shows a number that its object keeps up to date.
    notes: &[Note::Unproven("the object's scale is taken as its absolute one")],
    build,
};

struct Radius {
    point: i32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let strength = b.float_input("m_flOpStrength")?;
    b.expect("m_flOpStrength", strength.literal() == Some(1.0));
    for field in ["m_flOpStartFadeInTime", "m_flOpEndFadeInTime", "m_flOpStartFadeOutTime", "m_flOpEndFadeOutTime"] {
        let fade = b.float_or(field, 0.0)?;
        b.expect(field, fade == 0.0);
    }
    Ok(Built::initializer(Radius { point: b.int("m_nControlPoint")? }))
}

impl Initializer for Radius {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: Attribute::RADIUS.set(), ..Access::default() }
    }

    // A draw between the scale and the scale, so it does not show; but the numbers are gone.
    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let scale = cx.object_scale(self.point);
        for i in new {
            cx.random.query();
            cx.particles.set_float(Attribute::RADIUS, i, scale);
        }
    }

    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        let scale = cx.object_scale(self.point);
        for group in groups {
            cx.random.four();
            for i in group * 4..group * 4 + 4 {
                cx.particles.set_float(Attribute::RADIUS, i, scale);
            }
        }
    }
}
