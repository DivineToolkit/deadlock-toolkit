// Maps one number of every particle onto another in a single step: at a time of the effect, or at a share of each life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RemapScalarOnceTimed", list: List::Operators, engine: &[0x1CE690, 0x1CE330, 0x1CE700], notes: &[], build };

struct RemapOnce {
    from: Attribute,
    to: Attribute,
    input: [f32; 2],
    output: [f32; 2],
    /// A share of each particle's life if `by_life`, else the effect's time.
    at: f32,
    by_life: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let [from, to] = ["m_nFieldInput", "m_nFieldOutput"].map(|field| match b.attribute(field) {
        Ok(a) if a.kind() != AttributeKind::Float => Err(BuildError(Reason::Field { field: format!("{field} = {a}") })),
        a => a,
    });
    let (from, to) = (from?, to?);
    let mut output = [b.float("m_flOutputMin")?, b.float("m_flOutputMax")?];
    // An alpha is given nothing outside 0 to 1.
    if to == Attribute::ALPHA || to == Attribute::ALPHA2 {
        output = output.map(math::saturate);
    }
    Ok(Built::operator(RemapOnce {
        from,
        to,
        input: [b.float("m_flInputMin")?, b.float("m_flInputMax")?],
        output,
        at: b.float("m_flRemapTime")?,
        by_life: b.bool("m_bProportional")?,
    }))
}

impl RemapOnce {
    fn mapped(&self, value: f32) -> f32 {
        let ([min, max], [low, high]) = (self.input, self.output);
        if min == max {
            return if value - max < 0.0 { low } else { high };
        }
        math::saturate((value - min) / (max - min)) * (high - low) + low
    }

    /// Whether a particle of this age gets to its time in this step.
    fn is_now(&self, age: f32, life: f32, dt: f32) -> bool {
        let life = life + f32::EPSILON;
        let share = age / life;
        share > self.at && dt / life + self.at > share
    }
}

/// Whether it has run, which only a restart takes back.
#[derive(Debug, Clone, Copy, Default)]
struct Done(bool);

impl Operator for RemapOnce {
    type State = Done;

    fn access(&self) -> Access {
        Access { reads: self.from.set() | Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(), writes: self.to.set(), ..Access::default() }
    }

    fn run(&self, done: &mut Done, cx: &mut StepCx, strength: f32) {
        if !self.by_life {
            if done.0 || cx.time.current.partial_cmp(&self.at) != Some(std::cmp::Ordering::Greater) {
                return;
            }
            done.0 = true;
        }
        for i in 0..cx.particles.len() {
            let age = cx.time.current - cx.particles.float(Attribute::CREATION_TIME, i);
            if !self.by_life || self.is_now(age, cx.particles.float(Attribute::LIFETIME, i), cx.time.dt) {
                let current = cx.particles.float(self.to, i);
                let v = (self.mapped(cx.particles.float(self.from, i)) - current) * strength + current;
                cx.particles.set_float(self.to, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(input: [f32; 2]) -> RemapOnce {
        RemapOnce { from: Attribute::ALPHA, to: Attribute::RADIUS, input, output: [10.0, 30.0], at: 0.5, by_life: true }
    }

    // 1CE700
    #[test]
    fn a_particle_is_mapped_in_one_step_of_its_life() {
        let o = op([0.0, 1.0]);
        assert_eq!([0.9, 1.0, 1.1, 1.24, 1.3].map(|age| o.is_now(age, 2.0, 0.25)), [false, false, true, true, false]);
    }

    #[test]
    fn a_span_of_no_length_takes_one_side() {
        assert_eq!([0.0, 2.0, 9.0].map(|v| op([1.0, 3.0]).mapped(v)), [10.0, 20.0, 30.0]);
        assert_eq!([1.0, 2.0, 3.0].map(|v| op([2.0, 2.0]).mapped(v)), [10.0, 30.0, 30.0]);
    }
}
