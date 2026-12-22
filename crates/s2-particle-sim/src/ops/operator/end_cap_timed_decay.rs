// Kills every particle a while after the stop.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_EndCapTimedDecay", list: List::Operators, engine: &[0x1D67D0], notes: &[], build };

struct TimedDecay {
    after: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(TimedDecay { after: b.float_input_or("m_flDecayTime", 0.0)? }))
}

impl Operator for TimedDecay {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        // Read before the stop too, which shows when it draws.
        let after = self.after.collection(cx);
        // It asks for the endcap itself: files leave its state at the default.
        if cx.time.in_endcap && cx.time.endcap_age() > after {
            (0..cx.particles.len()).for_each(|i| cx.kill(i));
        }
    }
}
