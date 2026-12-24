// Wakes a few children of one group, chosen at random, and stops the others; once.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_ChooseRandomChildrenInGroup", list: List::PreEmission, engine: &[0x28E810, 0x28E700], notes: &[], build };

struct Choose {
    group: i64,
    number: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let group = b.int("m_nChildGroupID")?.into();
    let number = b.float_input("m_flNumberOfChildren")?;
    Ok(Built::operator(Choose { group, number }))
}

impl Choose {
    /// The children of the group.
    fn group(&self, cx: &StepCx) -> Vec<usize> {
        cx.children().enumerate().filter(|(_, c)| i64::from(c.group()) == self.group).map(|(k, _)| k).collect()
    }

    fn sleep_all(&self, cx: &mut StepCx) {
        for k in self.group(cx) {
            cx.put_child_to_sleep(k);
        }
    }
}

impl Operator for Choose {
    /// Whether the children are chosen.
    type State = bool;

    fn access(&self) -> Access {
        Access::default()
    }

    fn begin(&self, _: &mut bool, cx: &mut StepCx) {
        self.sleep_all(cx);
    }

    /// The same as when it is created.
    fn restart(&self, chosen: &mut bool, cx: &mut StepCx) {
        *chosen = false;
        self.sleep_all(cx);
    }

    // The strength is not used.
    fn run(&self, chosen: &mut bool, cx: &mut StepCx, _: f32) {
        if cx.is_stopped() || *chosen {
            return;
        }
        *chosen = true;
        self.sleep_all(cx);
        let mut left = self.group(cx);
        let number = self.number.collection(cx);
        let mut taken = 0.0;
        while taken < number && !left.is_empty() {
            let pick = truncate(left.len() as f32 * cx.random.query()).max(0) as usize;
            let k = left.remove(pick.min(left.len() - 1));
            cx.wake_child(k);
            cx.restart_child(k);
            taken += 1.0;
        }
        for k in left {
            cx.wake_child(k);
            cx.stop_child(k, Stop { remove_all: true, wake_on_stop: true, ..Stop::default() });
        }
    }
}
