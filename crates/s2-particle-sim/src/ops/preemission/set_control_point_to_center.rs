// Puts a control point in the middle of the particles.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_SetControlPointToCenter",
    list: List::PreEmission,
    engine: &[0x2868E0, 0x128D10, 0x4A1E0, 0x4A850, 0x360E0],
    notes: &[Note::Unproven("the box leaves out the models a renderer draws")],
    build,
};

struct Center {
    point: usize,
    offset: Vec3,
    /// The mean of the places, otherwise the middle of the box round all of it.
    mean: bool,
    /// 0 for the system's own point, 1 for its parent's, anything else for the topmost system's.
    owner: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Center {
        point: b.int("m_nCP1")?.clamp(0, 63) as usize,
        offset: b.vector("m_vecCP1Pos")?,
        mean: b.bool("m_bUseAvgParticlePos")?,
        owner: b.choice("m_nSetParent")?,
    }))
}

impl Operator for Center {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), bounds: true, ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let count = cx.particles.len();
        let middle = if self.mean && count != 0 {
            let sum = (0..count).fold([0.0; 3], |sum, i| math::add(sum, cx.particles.vector(Attribute::POSITION, i)));
            math::scale(sum, 1.0 / count as f32)
        } else {
            let [min, max] = cx.bounds();
            math::scale(math::add(max, min), 0.5)
        };
        let position = math::add(middle, self.offset);
        match self.owner {
            0 => cx.place_point(self.point, position),
            owner => cx.place_point_above(owner != 1, self.point, position),
        };
    }
}
