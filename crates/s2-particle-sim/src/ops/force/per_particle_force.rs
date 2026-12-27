// A force of its own for every particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_PerParticleForce", list: List::Forces, engine: &[0x113F60], notes: &[], build };

struct Push {
    scale: FloatValue,
    force: VectorValue,
    /// The point whose axes the force is given on.
    point: Option<usize>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let scale = b.float_input("m_flForceScale")?;
    let force = b.vector_input("m_vForce")?;
    let point = usize::try_from(b.int("m_nCP")?).ok();
    Ok(Built::force(Push { scale, force, point }))
}

impl Force for Push {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn add(&self, _: &mut (), cx: &mut StepCx, strength: f32, total: &mut [Vec3]) {
        let scale = self.scale.reader(cx);
        let mut force = self.force.reader(cx);
        let rows = self.point.map(|p| cx.points.get(p)).map(|p| std::array::from_fn(|k| [p.forward[k], p.left[k], p.up[k]]));
        for (i, total) in total.iter_mut().enumerate() {
            let by = strength * scale.at(cx, i);
            let v = force.at(cx, i);
            let v = rows.as_ref().map_or(v, |rows| math::turn(rows, v));
            *total = math::add(math::scale(v, by), *total);
        }
    }
}
