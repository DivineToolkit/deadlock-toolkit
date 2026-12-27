// Freezes the system and all below it a while after the stop.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_EndCapTimedFreeze", list: List::Operators, engine: &[0x1D61E0, 0x47010], notes: &[], build };

struct TimedFreeze {
    after: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(TimedFreeze { after: b.float_input("m_flFreezeTime")? }))
}

impl Operator for TimedFreeze {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        // Unlike for the decay the time is not read before the stop.
        if cx.time.in_endcap && cx.time.endcap_age() > self.after.collection(cx) {
            cx.freeze();
        }
    }
}
