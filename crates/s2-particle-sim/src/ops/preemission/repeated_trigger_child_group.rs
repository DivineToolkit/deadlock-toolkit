// Starts sleeping children of one group again, a few at a time with a pause between the bunches.
use s2_particle_sim::op::prelude::*;
use s2_particle_sim::Sim;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RepeatedTriggerChildGroup",
    list: List::PreEmission,
    engine: &[0x28D810, 0x28D7A0],
    notes: &[Note::Unproven("a child whose emission the game's own code paused is started like the others")],
    build,
};

struct Repeat {
    group: i64,
    /// Seconds from one child to the next.
    refire: FloatValue,
    size: FloatValue,
    /// Seconds added after the last child of a bunch.
    cooldown: FloatValue,
    /// No more sleeping children are looked at than there are particles.
    limit: bool,
}

#[derive(Debug, Clone)]
struct Bunch {
    begun: bool,
    size: i32,
    started: i32,
    next: f32,
}

impl Default for Bunch {
    fn default() -> Self {
        Bunch { begun: false, size: 0, started: 0, next: -1.0 }
    }
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let group = b.int("m_nChildGroupID")?.into();
    let refire = b.float_input("m_flClusterRefireTime")?;
    let size = b.float_input("m_flClusterSize")?;
    let cooldown = b.float_input("m_flClusterCooldown")?;
    let limit = b.bool("m_bLimitChildCount")?;
    Ok(Built::operator(Repeat { group, refire, size, cooldown, limit }))
}

impl Repeat {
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

impl Bunch {
    /// Sets the time for the next child, after a pause and with a new size when the bunch is full.
    fn advance(&mut self, now: f32, refire: f32, size: i32, cooldown: impl FnOnce() -> f32) {
        self.next = now + refire;
        if self.started > self.size {
            self.next += cooldown();
            self.started = 0;
            self.size = size;
        }
    }
}

impl Operator for Repeat {
    type State = Bunch;

    fn access(&self) -> Access {
        Access::default()
    }

    /// The children sleep before the system first runs, so also under one that waits.
    fn begin(&self, _: &mut Bunch, cx: &mut StepCx) {
        self.sleep_all(cx);
    }

    /// The same as when it is created.
    fn restart(&self, state: &mut Bunch, cx: &mut StepCx) {
        *state = Bunch::default();
        self.sleep_all(cx);
    }

    // The strength is not used.
    fn run(&self, state: &mut Bunch, cx: &mut StepCx, _: f32) {
        if cx.is_stopped() {
            return;
        }
        let size = truncate(self.size.collection(cx));
        if !state.begun {
            self.sleep_all(cx);
            state.begun = true;
            state.size = size;
        }
        // One that has nothing left to do goes back to sleep. The game leaves out those whose emission its own code
        // paused (`4C8D0`), which no function of an effect does.
        let done: Vec<usize> = self.group(cx).into_iter().filter(|k| cx.children().nth(*k).is_some_and(Sim::is_finished)).collect();
        for k in done {
            cx.put_child_to_sleep(k);
        }
        if cx.time.current < state.next {
            return;
        }
        let limit = if self.limit { cx.particles.len() } else { usize::MAX };
        let asleep: Vec<usize> = self.group(cx).into_iter().filter(|k| cx.children().nth(*k).is_some_and(|c| c.time().current < 0.0)).take(limit).collect();
        if !asleep.is_empty() {
            let pick = truncate(asleep.len() as f32 * cx.random.query()).max(0) as usize;
            if let Some(&k) = asleep.get(pick) {
                cx.wake_child(k);
                cx.restart_child(k);
                state.started += 1;
            }
        }
        let refire = self.refire.collection(cx);
        state.advance(cx.time.current, refire, size, || self.cooldown.collection(cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bunch(size: i32, started: i32) -> Bunch {
        Bunch { begun: true, size, started, next: 0.0 }
    }

    // 28E5AF to 28E5E0
    #[test]
    fn the_next_child_after_the_refire_time() {
        let mut b = bunch(2, 2);
        b.advance(1.0, 0.25, 7, || panic!("the bunch is not full"));
        assert_eq!((b.next, b.started, b.size), (1.25, 2, 2));
    }

    #[test]
    fn a_full_bunch_pauses_and_takes_the_new_size() {
        let mut b = bunch(2, 3);
        b.advance(1.0, 0.25, 7, || 2.0);
        assert_eq!((b.next, b.started, b.size), (3.25, 0, 7));
    }

    #[test]
    fn a_size_of_nought_pauses_after_every_child() {
        let mut b = bunch(0, 1);
        b.advance(0.0, 1.0, 0, || 4.0);
        assert_eq!((b.next, b.started), (5.0, 0));
    }

    #[test]
    fn starts_at_once() {
        assert!(Bunch::default().next < 0.0 && !Bunch::default().begun);
    }
}
