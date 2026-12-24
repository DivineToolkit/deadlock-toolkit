// Moves a vector of every particle towards a value over part of its life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_LerpVector", list: List::Operators, engine: &[0x1D1640, 0x1C9640, 0x1CEA30], notes: &[], build };

struct Lerp {
    field: Attribute,
    output: Vec3,
    time: [f32; 2],
    method: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let output = b.vector("m_vecOutput")?;
    let time = [b.float("m_flStartTime")?, b.float("m_flEndTime")?];
    Ok(Built::operator(Lerp { field, output, time, method: b.choice("m_nSetMethod")? }))
}

impl Lerp {
    /// How far the way has gone at this age, or none outside the window.
    fn ramp(&self, age: f32) -> Option<f32> {
        let [start, end] = self.time;
        if !(start <= age && age <= end) {
            return None;
        }
        if start == end {
            return Some(if age - end < 0.0 { 0.0 } else { 1.0 });
        }
        Some(math::saturate((age - start) / (end - start)) + 0.0)
    }

    /// `base` is the value the way starts from: the initial one for the two methods about it, else the one now.
    fn result(&self, base: Vec3, current: Vec3, dt: f32, part: f32) -> Vec3 {
        std::array::from_fn(|k| {
            let target = match self.method {
                1 => self.output[k] * base[k],
                2 => self.output[k] + base[k],
                3 => self.output[k] * dt + current[k],
                4 => self.output[k] * current[k],
                5 => self.output[k] + current[k],
                _ => self.output[k],
            };
            (target - base[k]) * part + base[k]
        })
    }

    fn takes_initial(&self) -> bool {
        matches!(self.method, 1 | 2)
    }
}

impl Operator for Lerp {
    type State = ();

    fn access(&self) -> Access {
        let initial = if self.takes_initial() { self.field.set() } else { AttributeSet::EMPTY };
        Access { reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(), writes: self.field.set(), initial, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        for i in 0..cx.particles.len() {
            let life = cx.particles.float(Attribute::LIFETIME, i) + f32::EPSILON;
            let age = (cx.time.current - cx.particles.float(Attribute::CREATION_TIME, i)) / life;
            let Some(ramp) = self.ramp(age) else { continue };
            let current = cx.particles.vector(self.field, i);
            let base = if self.takes_initial() { cx.particles.initial_vector(self.field, i) } else { current };
            let v = self.result(base, current, cx.time.dt, ramp * strength);
            cx.particles.set_vector(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lerp(method: i64) -> Lerp {
        Lerp { field: Attribute::NORMAL, output: [8.0; 3], time: [0.25, 0.75], method }
    }

    // 1801D1750
    #[test]
    fn the_way_runs_over_the_window() {
        let a = lerp(0);
        assert_eq!([a.ramp(0.0), a.ramp(0.25), a.ramp(0.5), a.ramp(0.8)], [None, Some(0.0), Some(0.5), None]);
    }

    #[test]
    fn a_window_of_no_length_is_a_step() {
        let a = Lerp { time: [0.5, 0.5], ..lerp(0) };
        assert_eq!(a.ramp(0.5), Some(1.0));
    }

    // 1801D1830
    #[test]
    fn each_method_starts_from_its_base() {
        let at = |m| lerp(m).result([2.0; 3], [10.0; 3], 0.5, 0.5)[0];
        assert_eq!([0, 1, 2, 3, 4, 5].map(at), [5.0, 9.0, 6.0, 8.0, 41.0, 10.0]);
    }
}
