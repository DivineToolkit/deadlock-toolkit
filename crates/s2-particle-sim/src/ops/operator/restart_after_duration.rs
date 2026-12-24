// Makes the system's functions, or those of a group of children, begin anew again and again.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RestartAfterDuration", list: List::Operators, engine: &[0x1FA090, 0x1FA040, 0x1F9FF0], notes: &[], build };

struct RestartAfter {
    durations: [f32; 2],
    /// A component of a control point that the duration is multiplied by.
    scale: Option<(usize, usize)>,
    /// Only the children of this group.
    group: Option<i32>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Wait {
    from: f32,
    duration: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = usize::try_from(b.int("m_nCP")?.min(64)).ok();
    let field = usize::try_from(b.int("m_nCPField")?.min(2)).ok();
    let group = b.int("m_nChildGroupID")?;
    Ok(Built::operator(RestartAfter {
        durations: [b.float("m_flDurationMin")?, b.float("m_flDurationMax")?],
        scale: point.zip(field),
        group: b.bool("m_bOnlyChildren")?.then_some(group),
    }))
}

impl RestartAfter {
    fn draw(&self, random: &mut Random) -> f32 {
        let [min, max] = self.durations;
        (max - min) * random.query() + min
    }
}

impl Operator for RestartAfter {
    type State = Wait;

    fn access(&self) -> Access {
        Access::default()
    }

    fn create(&self, random: &mut Random) -> Wait {
        Wait { from: 0.0, duration: self.draw(random) }
    }

    // Slot 21 is empty.
    fn restart(&self, _: &mut Wait, _: &mut StepCx) {}

    fn run(&self, wait: &mut Wait, cx: &mut StepCx, _strength: f32) {
        if cx.is_stopped() {
            return;
        }
        let scale = self.scale.map_or(1.0, |(point, k)| cx.points.get(point).position[k]);
        let is_over = cx.time.current > wait.duration * scale + wait.from;
        if !is_over {
            return;
        }
        let Some(group) = self.group else {
            cx.restart_functions();
            return;
        };
        let children: Vec<usize> = cx.children().enumerate().filter(|(_, c)| c.group() == group).map(|(k, _)| k).collect();
        children.into_iter().for_each(|k| cx.restart_child(k));
        self.restarted(wait, cx);
    }

    fn restarted(&self, wait: &mut Wait, cx: &mut StepCx) {
        *wait = Wait { from: cx.time.current, duration: self.draw(&mut cx.random) };
    }
}
