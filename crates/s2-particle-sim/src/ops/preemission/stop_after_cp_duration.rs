// Stops the system once it is older than a value.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_StopAfterCPDuration", list: List::PreEmission, engine: &[0x287490], notes: &[], build };

struct StopAfter {
    duration: FloatValue,
    remove_all: bool,
    play_endcap: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let duration = b.float_input("m_flDuration")?;
    let remove_all = b.bool("m_bDestroyImmediately")?;
    let play_endcap = b.bool("m_bPlayEndCap")?;
    Ok(Built::operator(StopAfter { duration, remove_all, play_endcap }))
}

impl Operator for StopAfter {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        // A stopped system is left alone, its duration not even looked at (`2874B8`).
        if cx.is_stopped() {
            return;
        }
        let duration = self.duration.collection(cx);
        if cx.time.current > duration {
            cx.stop(Stop { infinite_only: false, remove_all: self.remove_all, wake_on_stop: true, play_endcap: self.play_endcap });
        }
    }
}
