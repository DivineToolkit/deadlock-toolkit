// Removes the particles inside or outside of the model at a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_ModelCull",
    list: List::Operators,
    engine: &[0x1F2620, 0x4EB80],
    notes: &[
        Note::Unproven("the box round the model is the one things collide with in the game, and here the one it is seen by"),
        Note::Rounding("where a hitbox is comes from a matrix in the game and is given as a rotation here"),
    ],
    build,
};

struct Cull {
    hitboxes: HitboxInput,
    /// Whether the box round the whole model is enough.
    whole: bool,
    outside: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    Ok(Built::operator(Cull { hitboxes: b.hitboxes(Some(point))?, whole: b.bool("m_bBoundBox")?, outside: b.bool("m_bCullOutside")? }))
}

fn within(p: Vec3, mins: Vec3, maxs: Vec3) -> bool {
    (0..3).all(|k| p[k] <= maxs[k] && mins[k] <= p[k])
}

impl Operator for Cull {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        // The game gives no answer without a model or for one without hitboxes.
        let Some(hitboxes) = cx.hitboxes(&self.hitboxes, false).filter(|h| !h.now.is_empty() && !h.is_bounds) else { return };
        let Some([mins, maxs]) = cx.model_bounds(&self.hitboxes) else { return };
        let tells = cx.answers(Events::CULLED);
        for i in 0..cx.particles.len() {
            let p = cx.particles.vector(Attribute::POSITION, i);
            // Client `185FE30`.
            let inside = within(p, mins, maxs) && (self.whole || hitboxes.now.iter().any(|b| within(b.transform.relative(p), b.mins, b.maxs)));
            if inside != self.outside {
                if tells {
                    cx.raise(Events::CULLED, i);
                }
                cx.kill(i);
            }
        }
    }
}
