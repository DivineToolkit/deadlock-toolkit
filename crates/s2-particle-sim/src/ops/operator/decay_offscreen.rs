// Kills particles at the end of their life once the system was out of sight for a while.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_DecayOffscreen", list: List::Operators, engine: &[0x1D59E0, 0x1D59D0], notes: &[], build };

struct Decay {
    after: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Decay { after: b.float_input("m_flOffscreenTime")? }))
}

impl Operator for Decay {
    /// When it was last in sight.
    type State = f64;

    fn access(&self) -> Access {
        Access { reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(), bounds: true, ..Access::default() }
    }

    fn begin(&self, seen: &mut f64, cx: &mut StepCx) {
        *seen = cx.time.current.into();
    }

    fn restart(&self, seen: &mut f64, cx: &mut StepCx) {
        *seen = cx.time.current.into();
    }

    // The strength is not used.
    fn run(&self, seen: &mut f64, cx: &mut StepCx, _: f32) {
        let now = f64::from(cx.time.current);
        if cx.is_in_sight() {
            *seen = now;
            return;
        }
        if now - *seen <= f64::from(self.after.collection(cx)) {
            return;
        }
        for i in 0..cx.particles.len() {
            let life = cx.particles.float(Attribute::LIFETIME, i);
            if life <= 0.0 || life <= cx.age(i) {
                cx.kill(i);
            }
        }
    }
}
