// Moves a value to a goal after the stop.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_LerpEndCapScalar", list: List::Operators, engine: &[0x1D1150, 0x1D1100], notes: &[], build };

struct Lerp {
    field: Attribute,
    goal: f32,
    time: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute_or("m_nFieldOutput", Attribute::RADIUS)?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(Lerp { field, goal: b.float_or("m_flOutput", 1.0)?, time: b.float_or("m_flLerpTime", 1.0)? }))
}

impl Lerp {
    /// How far the goal is reached some seconds after the first run.
    fn progress(&self, seconds: f32) -> f32 {
        math::saturate(seconds / (self.time + f32::EPSILON))
    }

    fn step(&self, from: f32, value: f32, t: f32, strength: f32) -> f32 {
        let goal = (self.goal - from) * t + from;
        (goal - value) * strength + value
    }
}

impl Operator for Lerp {
    /// When it first ran in an endcap. It does not ask when that began.
    type State = Option<f32>;

    fn access(&self) -> Access {
        let field = self.field.set();
        Access { reads: field, writes: field, initial: field, live: field, ..Access::default() }
    }

    /// The class has none, so after a restart it takes no values again.
    fn restart(&self, _: &mut Option<f32>, _: &mut StepCx) {}

    fn run(&self, start: &mut Option<f32>, cx: &mut StepCx, strength: f32) {
        if !cx.time.in_endcap {
            return;
        }
        let count = cx.particles.lanes();
        let start = *start.get_or_insert_with(|| {
            // From here on this is what other functions read as the value at creation.
            (0..count).for_each(|i| cx.particles.set_initial(self.field, i, cx.particles.get(self.field, i)));
            cx.time.current
        });
        let t = self.progress(cx.time.current - start);
        for i in 0..count {
            let v = self.step(cx.particles.initial_float(self.field, i), cx.particles.float(self.field, i), t, strength);
            cx.particles.set_float(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values after runs at these times, the first run at the first.
    fn values<const N: usize>(goal: f32, time: f32, strength: f32, at: [f32; N]) -> [f32; N] {
        let f = Lerp { field: Attribute::RADIUS, goal, time };
        let mut v = 1.0;
        at.map(|now| {
            v = f.step(1.0, v, f.progress(now - at[0]), strength);
            v
        })
    }

    // The engine's own code, run outside the game.
    #[test]
    fn the_way_to_the_goal() {
        assert_eq!(values(0.0, 0.5, 1.0, [2.0, 2.25, 2.5, 3.0]), [1.0, 0.500_000_1, 2.384_185_8e-7, 0.0]);
        assert_eq!(values(2.0, 1.0, 0.5, [2.0, 2.5, 3.0]), [1.0, 1.25, 1.625]);
        assert_eq!(values(0.0, 0.0, 1.0, [2.0, 2.125]), [1.0, 0.0]);
    }
}
