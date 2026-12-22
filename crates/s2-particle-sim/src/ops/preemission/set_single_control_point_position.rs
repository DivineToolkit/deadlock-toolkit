// Puts a control point at a position, in the world or relative to a transform.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetSingleControlPointPosition", list: List::PreEmission, engine: &[0x282FF0, 0x367F20, 0x360E0], notes: &[], build };

struct Place {
    point: Option<usize>,
    position: VectorValue,
    /// Counts as the world when it is not set.
    relative_to: TransformValue,
    once: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let position = b.vector_input("m_vecCP1Pos")?;
    let relative_to = if b.transform_is_set("m_transformInput")? { b.transform("m_transformInput")? } else { TransformValue::Identity };
    Ok(Built::operator(Place { point: usize::try_from(b.int("m_nCP1")?).ok(), position, relative_to, once: b.bool("m_bSetOnce")? }))
}

impl Operator for Place {
    /// Whether it has run.
    type State = bool;

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, done: &mut bool, cx: &mut StepCx, _strength: f32) {
        // Evaluated, and drawn, even when it is not used any more.
        let position = self.position.collection(cx);
        if self.once && std::mem::replace(done, true) {
            return;
        }
        let Some(point) = self.point else { return };
        let position = self.relative_to.place(&cx.points, position);
        cx.set_point(point, ControlPoint { position, ..cx.points.get(point) });
    }
}
