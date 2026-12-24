// Makes the children of a group begin anew each time a drawn duration has passed.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RestartAfterDuration", list: List::Operators, engine: &[0x1FA040, 0x1FA090], notes: &[], build };

struct Again {
    shortest: f32,
    longest: f32,
    /// The point and number the duration is multiplied by.
    scale: Option<(usize, i32)>,
    group: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // Otherwise the system restarts itself from inside its own step.
    if !b.bool("m_bOnlyChildren")? {
        return Err(BuildError(Reason::Field { field: "m_bOnlyChildren = false".into() }));
    }
    // Put in range after loading (`1F9FF0`).
    let point = usize::try_from(b.int("m_nCP")?.min(64)).ok();
    let field = b.int("m_nCPField")?.min(2);
    Ok(Built::operator(Again {
        shortest: b.float("m_flDurationMin")?,
        longest: b.float("m_flDurationMax")?,
        scale: point.filter(|_| field >= 0).map(|point| (point, field)),
        group: b.int("m_nChildGroupID")?.into(),
    }))
}

#[derive(Debug, Clone, Default)]
struct Wait {
    since: f32,
    duration: f32,
}

impl Again {
    fn draw(&self, cx: &mut StepCx) -> f32 {
        (self.longest - self.shortest) * cx.random.query() + self.shortest
    }
}

impl Operator for Again {
    type State = Wait;

    fn access(&self) -> Access {
        Access::default()
    }

    fn begin(&self, wait: &mut Wait, cx: &mut StepCx) {
        *wait = Wait { since: 0.0, duration: self.draw(cx) };
    }

    // A restart keeps the memory.
    fn restart(&self, _: &mut Wait, _: &mut StepCx) {}

    // The strength is not asked.
    fn run(&self, wait: &mut Wait, cx: &mut StepCx, _strength: f32) {
        if cx.is_stopped() {
            return;
        }
        let scale = self.scale.map_or(1.0, |(point, field)| cx.points.get(point).position.get(field as usize).copied().unwrap_or(0.0));
        if cx.time.current <= wait.duration * scale + wait.since {
            return;
        }
        let of_group: Vec<usize> = cx.children().enumerate().filter(|(_, c)| i64::from(c.group()) == self.group).map(|(k, _)| k).collect();
        for k in of_group {
            cx.restart_child(k);
        }
        *wait = Wait { since: cx.time.current, duration: self.draw(cx) };
    }
}
