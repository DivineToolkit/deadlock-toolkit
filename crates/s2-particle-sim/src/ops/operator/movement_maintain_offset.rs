// Lays the particles out in a line round their mean place, one step apart.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_MovementMaintainOffset", list: List::Operators, engine: &[0x1F4CE0, 0x367100, 0x124740], notes: &[], build };

struct Line {
    step: Vec3,
    /// The point whose axes the step is measured along; `None` below 0 for the world's.
    point: Option<usize>,
    by_radius: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Line {
        step: b.vector("m_vecOffset")?,
        point: usize::try_from(b.int("m_nCP")?.min(63)).ok(),
        by_radius: b.bool("m_bRadiusScale")?,
    }))
}

impl Operator for Line {
    type State = ();

    fn access(&self) -> Access {
        let moved = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads: moved, writes: moved, ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let count = cx.particles.len();
        let step = self.point.map_or(self.step, |index| {
            let point = cx.points.get(index);
            std::array::from_fn(|k| point.forward[k] * self.step[0] + point.left[k] * self.step[1] + point.up[k] * self.step[2])
        });
        let [mut middle, mut before] = [[0.0; 3]; 2];
        for i in 0..count {
            middle = math::add(middle, cx.particles.vector(Attribute::POSITION, i));
            before = math::add(before, cx.particles.vector(Attribute::PREVIOUS_POSITION, i));
        }
        let per = 1.0 / count as f32;
        (middle, before) = (math::scale(middle, per), math::scale(before, per));
        let gaps = (count as i32 - 1) as f32;
        // From half the line's length down, a step for each particle.
        let mut along = math::scale(math::scale(step, gaps), 0.5);
        for i in 0..count {
            let size = if self.by_radius { cx.particles.float(Attribute::RADIUS, i) } else { 1.0 };
            let offset = math::scale(along, size);
            along = math::sub(along, step);
            cx.particles.set_vector(Attribute::POSITION, i, math::add(offset, middle));
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::add(offset, before));
        }
    }
}
