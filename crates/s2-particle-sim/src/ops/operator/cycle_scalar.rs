// Takes a number of every particle up, or up and down, between two values over a given time.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_CycleScalar", list: List::Operators, engine: &[0x26E9D0, 0x26E960, 0x26E860, 0x26E880], notes: &[], build };

struct Cycle {
    field: Attribute,
    start: f32,
    end: f32,
    time: f32,
    /// Once to the end and back, and then stays at the start.
    once: bool,
    /// All particles follow the system's time, not their own age.
    together: bool,
    /// The point whose numbers scale the two values, and which of them.
    point: Option<usize>,
    low_part: Option<usize>,
    high_part: Option<usize>,
    method: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nDestField")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nDestField = {field}") }));
    }
    let [start, end, time] = [b.float("m_flStartValue")?, b.float("m_flEndValue")?, b.float("m_flCycleTime")?];
    let once = b.bool("m_bDoNotRepeatCycle")?;
    let together = b.bool("m_bSynchronizeParticles")?;
    let point = usize::try_from(b.int("m_nCPScale")?).ok();
    let mut part = |name| b.int(name).map(|i| usize::try_from(i).ok().map(|i| i.min(2)));
    let (low_part, high_part) = (part("m_nCPFieldMin")?, part("m_nCPFieldMax")?);
    let method = b.choice("m_nSetMethod")?;
    Ok(Built::operator(Cycle { field, start, end, time, once, together, point, low_part, high_part, method }))
}

impl Cycle {
    /// The value `time` seconds into the cycle: a triangle from `low` to `high` and back.
    fn wave(&self, time: f32, low: f32, high: f32) -> f32 {
        let length = if f32::EPSILON > self.time { f32::EPSILON } else { self.time };
        let mut per = 1.0 / length;
        let mut last = f32::MAX;
        if self.once {
            per *= 0.5;
            last = self.time;
        }
        let phase = if time < last { time } else { last } * per;
        let size = phase.abs();
        let mut whole = (size + 8_388_608.0) - 8_388_608.0;
        if size < whole {
            whole -= 1.0;
        }
        let part = f32::from_bits((size - whole).to_bits() ^ (size.to_bits() ^ phase.to_bits()));
        let double = part + part;
        let over = double - 1.0;
        let over = if 0.0 > over { 0.0 } else { over };
        (double - over * 2.0) * (high - low) + low
    }

    fn result(&self, v: f32, current: f32, initial: f32, dt: f32) -> f32 {
        match self.method {
            1 => v * initial,
            2 => v + initial,
            3 => v * dt + current,
            4 => v * current,
            5 => v + current,
            _ => v,
        }
    }

    fn scales(&self) -> bool {
        matches!(self.method, 1 | 2)
    }
}

impl Operator for Cycle {
    type State = ();

    fn access(&self) -> Access {
        Access {
            reads: if self.together { AttributeSet::EMPTY } else { Attribute::CREATION_TIME.set() },
            writes: self.field.set(),
            initial: if self.scales() { self.field.set() } else { AttributeSet::EMPTY },
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let (mut low, mut high) = (self.start, self.end);
        if let Some(point) = self.point {
            let position = cx.points.get(point).position;
            low *= self.low_part.map_or(1.0, |k| position[k]);
            high *= self.high_part.map_or(1.0, |k| position[k]);
        }
        let dt = cx.time.dt;
        for i in 0..cx.particles.lanes() {
            let time = if self.together { cx.time.current } else { cx.time.current - cx.particles.float(Attribute::CREATION_TIME, i) };
            let v = self.wave(time, low, high);
            let current = cx.particles.float(self.field, i);
            let initial = if self.scales() { cx.particles.initial_float(self.field, i) } else { 0.0 };
            cx.particles.set_float(self.field, i, self.result(v, current, initial, dt));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cycle(once: bool) -> Cycle {
        Cycle { field: Attribute::RADIUS, start: 2.0, end: 6.0, time: 4.0, once, together: true, point: None, low_part: None, high_part: None, method: 0 }
    }

    // 26EB13 to 26EB82: up in half the time and down in the other half.
    #[test]
    fn a_triangle_each_cycle() {
        assert_eq!([0.0, 1.0, 2.0, 3.0, 4.0, 5.0].map(|t| cycle(false).wave(t, 2.0, 6.0)), [2.0, 4.0, 6.0, 4.0, 2.0, 4.0]);
    }

    // 26EADA: once, the cycle takes twice the time and the particle stays where half of it ends.
    #[test]
    fn without_repeating_it_stops_at_the_end_value() {
        assert_eq!([0.0, 2.0, 4.0, 9.0].map(|t| cycle(true).wave(t, 2.0, 6.0)), [2.0, 4.0, 6.0, 6.0]);
    }

    // 26EB61: the part of a cycle keeps the sign of the time.
    #[test]
    fn a_time_below_zero_mirrors_past_the_start() {
        assert_eq!(cycle(false).wave(-1.0, 2.0, 6.0), 0.0);
    }

    #[test]
    fn each_method() {
        let all = [0, 1, 2, 3, 4, 5].map(|method| Cycle { method, ..cycle(false) }.result(4.0, 10.0, 3.0, 0.5));
        assert_eq!(all, [4.0, 12.0, 7.0, 12.0, 40.0, 14.0]);
    }
}
