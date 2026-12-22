// Writes each particle's velocity, or its direction, into a vector.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RemapVelocityToVector",
    list: List::Operators,
    engine: &[0x2009F0],
    notes: &[Note::Rounding("the game makes the direction with the processor's approximate root")],
    build,
};

struct RemapVelocity {
    field: Attribute,
    scale: f32,
    normalize: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(RemapVelocity { field, scale: b.float("m_flScale")?, normalize: b.bool("m_bNormalize")? }))
}

impl RemapVelocity {
    /// Never written: the positions it reads.
    fn is_idle(&self) -> bool {
        self.field == Attribute::POSITION || self.field == Attribute::PREVIOUS_POSITION
    }

    /// From the last step's movement; `None` leaves the value alone.
    fn velocity(&self, moved: Vec3, previous_dt: f32, reciprocal: Reciprocal) -> Option<Vec3> {
        if !self.normalize {
            return Some(math::scale(moved, self.scale / previous_dt.max(1e-20)));
        }
        // A particle that did not move has no direction.
        let square = (moved[1] * moved[1] + moved[0] * moved[0]) + moved[2] * moved[2];
        (square > 0.0).then(|| math::scale(math::scale(moved, reciprocal.refined_root(square)), self.scale))
    }
}

impl Operator for RemapVelocity {
    type State = ();

    fn access(&self) -> Access {
        let writes = if self.is_idle() { AttributeSet::EMPTY } else { self.field.set() };
        Access { reads: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(), writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        if self.is_idle() {
            return;
        }
        for i in 0..cx.particles.lanes() {
            let moved = math::sub(cx.particles.vector(Attribute::POSITION, i), cx.particles.vector(Attribute::PREVIOUS_POSITION, i));
            if let Some(v) = self.velocity(moved, cx.time.previous_dt, cx.reciprocal) {
                cx.particles.set_vector(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(scale: f32, normalize: bool) -> RemapVelocity {
        RemapVelocity { field: Attribute::NORMAL, scale, normalize }
    }

    // 180200BDE
    #[test]
    fn the_movement_over_the_step_before() {
        assert_eq!(op(2.0, false).velocity([1.0, -2.0, 0.5], 0.25, Reciprocal::Exact), Some([8.0, -16.0, 4.0]));
        assert_eq!(op(1.0, false).velocity([0.0; 3], 0.25, Reciprocal::Exact), Some([0.0; 3]));
    }

    // 180200AF0
    #[test]
    fn the_direction_scaled_whatever_the_step() {
        assert_eq!(op(10.0, true).velocity([0.0, 3.0, 4.0], 100.0, Reciprocal::Exact).map(|v| v.map(|c| (c * 1e4).round())), Some([0.0, 60_000.0, 80_000.0]));
        assert_eq!(op(10.0, true).velocity([0.0; 3], 0.25, Reciprocal::Exact), None);
    }

    #[test]
    fn the_positions_are_never_written() {
        let writes = |field| RemapVelocity { field, scale: 1.0, normalize: false }.access().writes;
        assert_eq!([writes(Attribute::POSITION), writes(Attribute::PREVIOUS_POSITION)], [AttributeSet::EMPTY; 2]);
        assert_eq!(writes(Attribute::NORMAL), Attribute::NORMAL.set());
    }
}
