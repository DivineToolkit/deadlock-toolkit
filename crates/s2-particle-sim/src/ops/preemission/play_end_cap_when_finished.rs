// Stops the system, with its endcap, once nothing more will come of it.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::{Particles, Sim};

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_PlayEndCapWhenFinished", list: List::PreEmission, engine: &[0x28C6B0, 0x28C420, 0x4C370], notes: &[], build };

struct WhenFinished {
    /// The particles still alive are not waited for.
    on_emission_end: bool,
    with_children: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let on_emission_end = b.bool("m_bFireOnEmissionEnd")?;
    let with_children = b.bool("m_bIncludeChildren")?;
    Ok(Built::operator(WhenFinished { on_emission_end, with_children }))
}

/// Whether every particle is past its lifetime after this step.
fn all_expiring(p: &Particles, time: &Time) -> bool {
    (0..p.len()).all(|i| time.current - p.float(Attribute::CREATION_TIME, i) + time.dt > p.float(Attribute::LIFETIME, i))
}

impl WhenFinished {
    /// A system only for the endcap counts as done, and what is below it is not asked (`28C42D`).
    fn is_done(&self, sim: &Sim) -> bool {
        sim.is_endcap_only()
            || sim.emitters_finished()
                && (self.on_emission_end || all_expiring(sim.particles(), &sim.time()))
                && (!self.with_children || sim.children().all(|c| self.is_done(c)))
    }
}

impl Operator for WhenFinished {
    /// Whether it has fired.
    type State = bool;

    fn access(&self) -> Access {
        Access { reads: Attribute::CREATION_TIME.set() | Attribute::LIFETIME.set(), ..Access::default() }
    }

    // The engine has no restart here: it fires once in the life of the effect.
    fn restart(&self, _: &mut bool, _: &mut StepCx) {}

    // The strength is not asked.
    fn run(&self, fired: &mut bool, cx: &mut StepCx, _strength: f32) {
        let done = || {
            cx.emitters_finished()
                && (self.on_emission_end || all_expiring(&cx.particles, &cx.time))
                && (!self.with_children || cx.children().all(|c| self.is_done(c)))
        };
        if *fired || !(cx.is_endcap_only() || done()) {
            return;
        }
        *fired = true;
        cx.stop(Stop { wake_on_stop: true, play_endcap: true, ..Stop::default() });
    }
}
