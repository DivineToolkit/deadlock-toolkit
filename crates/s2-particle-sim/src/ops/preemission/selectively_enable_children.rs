// Keeps a run of the children of one group going and stops the others.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::Sim;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SelectivelyEnableChildren", list: List::PreEmission, engine: &[0x28B460], notes: &[], build };

struct Select {
    group: FloatValue,
    first: FloatValue,
    number: FloatValue,
    play_endcap: bool,
    destroy: bool,
}

#[derive(Debug, Clone, Default)]
struct Chosen {
    /// The children in the group, counted on the first run, which puts them all to sleep.
    children: Option<i32>,
    number: i32,
    first: i32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let group = b.float_input("m_nChildGroupID")?;
    let first = b.float_input("m_nFirstChild")?;
    let number = b.float_input("m_nNumChildrenToEnable")?;
    let play_endcap = b.bool("m_bPlayEndcapOnStop")?;
    let destroy = b.bool("m_bDestroyImmediately")?;
    Ok(Built::operator(Select { group, first, number, play_endcap, destroy }))
}

impl Select {
    fn choose(&self, cx: &mut StepCx, group: &[usize], first: i32, number: i32) {
        let mut on = 0;
        for (i, &k) in group.iter().enumerate() {
            let Some(child) = cx.children().nth(k) else { continue };
            let (time, endcap) = (child.time().current, child.time().in_endcap);
            if i as i64 >= i64::from(first) && on < number {
                if time < 0.0 {
                    cx.wake_child(k);
                    cx.restart_child(k);
                    cx.start_child(k);
                }
                on += 1;
            } else if time > 0.0 && (self.destroy || !endcap) {
                let stop = Stop { remove_all: self.destroy, wake_on_stop: true, play_endcap: self.play_endcap, ..Stop::default() };
                cx.stop_child(k, stop);
                if self.destroy {
                    cx.put_child_to_sleep(k);
                }
            }
        }
    }
}

impl Operator for Select {
    type State = Chosen;

    fn access(&self) -> Access {
        Access::default()
    }

    // The strength is not used.
    fn run(&self, state: &mut Chosen, cx: &mut StepCx, _: f32) {
        let id = i64::from(truncate(self.group.collection(cx)));
        let first = truncate(self.first.collection(cx));
        let number = truncate(self.number.collection(cx)).max(0);
        let group: Vec<usize> = cx.children().enumerate().filter(|(_, c)| i64::from(c.group()) == id).map(|(k, _)| k).collect();
        let children = *state.children.get_or_insert_with(|| {
            group.iter().for_each(|&k| cx.put_child_to_sleep(k));
            group.len() as i32
        });
        let number = number.min(children.wrapping_sub(first));
        // One that has nothing left to do goes back to sleep, as under the repeated trigger.
        let done: Vec<usize> = group.iter().copied().filter(|&k| cx.children().nth(k).is_some_and(Sim::is_finished)).collect();
        done.into_iter().for_each(|k| cx.put_child_to_sleep(k));
        if (number, first) != (state.number, state.first) {
            (state.number, state.first) = (number, first);
            self.choose(cx, &group, first, number);
        }
    }
}
