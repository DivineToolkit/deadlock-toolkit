// Wakes as many children of one group as the system has particles.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::Sim;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_EnableChildrenFromParentParticleCount", list: List::PreEmission, engine: &[0x28AB70, 0x28AB00], notes: &[], build };

struct Enable {
    group: i64,
    first: i32,
    most: FloatValue,
    /// Whether children above the number are stopped.
    disable: bool,
    play_endcap: bool,
    destroy: bool,
}

#[derive(Debug, Clone, Default)]
struct Woken {
    begun: bool,
    running: i32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Enable {
        group: b.int("m_nChildGroupID")?.into(),
        first: b.int("m_nFirstChild")?,
        most: b.float_input("m_nNumChildrenToEnable")?,
        disable: b.bool("m_bDisableChildren")?,
        play_endcap: b.bool("m_bPlayEndcapOnStop")?,
        destroy: b.bool("m_bDestroyImmediately")?,
    }))
}

impl Enable {
    fn group(&self, cx: &StepCx) -> Vec<usize> {
        cx.children().enumerate().filter(|(_, c)| i64::from(c.group()) == self.group).map(|(k, _)| k).collect()
    }

    fn sleep_all(&self, cx: &mut StepCx) {
        for k in self.group(cx) {
            cx.put_child_to_sleep(k);
        }
    }
}

impl Operator for Enable {
    type State = Woken;

    fn access(&self) -> Access {
        Access::default()
    }

    fn begin(&self, _: &mut Woken, cx: &mut StepCx) {
        self.sleep_all(cx);
    }

    /// The same as when it is created.
    fn restart(&self, state: &mut Woken, cx: &mut StepCx) {
        *state = Woken::default();
        self.sleep_all(cx);
    }

    // The strength is not used.
    fn run(&self, state: &mut Woken, cx: &mut StepCx, _: f32) {
        let group = self.group(cx);
        if !std::mem::replace(&mut state.begun, true) {
            // Here the children of every group count.
            for &k in group.iter().filter(|k| **k as i64 >= i64::from(self.first)) {
                cx.put_child_to_sleep(k);
            }
        }
        let most = truncate(self.most.collection(cx));
        let mut limit = (cx.particles.len() as i32).wrapping_sub(self.first).min(cx.children().count() as i32);
        if most >= 0 {
            limit = limit.min(most);
        }
        if limit == 0 {
            return;
        }
        let mut left = limit;
        for (i, k) in (0..).zip(group) {
            if cx.children().nth(k).is_some_and(Sim::is_finished) {
                cx.put_child_to_sleep(k);
            }
            let Some((time, endcap)) = cx.children().nth(k).map(|c| (c.time().current, c.time().in_endcap)) else { continue };
            let mut asleep = time < 0.0;
            if self.disable && (i < self.first || i >= limit) && time > 0.0 && (self.destroy || !endcap) {
                cx.stop_child(k, Stop { remove_all: self.destroy, wake_on_stop: true, play_endcap: self.play_endcap, ..Stop::default() });
                if self.destroy {
                    cx.put_child_to_sleep(k);
                    asleep = true;
                }
                state.running -= 1;
            }
            if i >= self.first && left != 0 && state.running < limit && asleep {
                cx.wake_child(k);
                left -= 1;
                state.running += 1;
            }
        }
    }
}
