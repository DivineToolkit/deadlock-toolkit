// Pushes a vector of every particle up and down along one wave of the system's time.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_OscillateVectorSimple", list: List::Operators, engine: &[0x1CB260, 0x1CB220], notes: &[], build };

struct Oscillate {
    field: Attribute,
    rate: Vec3,
    frequency: Vec3,
    mult: f32,
    add: f32,
    /// The place before moves along, so that the push leaves no speed.
    offset: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nField")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nField = {field}") }));
    }
    Ok(Built::operator(Oscillate {
        field,
        rate: b.vector("m_Rate")?,
        frequency: b.vector("m_Frequency")?,
        mult: b.float("m_flOscMult")?,
        add: b.float("m_flOscAdd")?,
        offset: b.bool("m_bOffset")?,
    }))
}

impl Oscillate {
    /// What a step adds to every particle; `seconds` is the step times the strength.
    fn push(&self, time: f32, seconds: f32) -> Vec3 {
        let phase = self.mult * time + self.add;
        std::array::from_fn(|k| (self.rate[k] * seconds) * math::wave(self.frequency[k] * phase))
    }

    /// Colours stay within 0 and 1; what is no number goes to 1.
    fn add_to(&self, value: Vec3, push: Vec3) -> Vec3 {
        let shade = self.field == Attribute::TINT || self.field == Attribute::GLOW;
        std::array::from_fn(|k| {
            let sum = value[k] + push[k];
            if !shade {
                return sum;
            }
            let sum = if sum < 1.0 { sum } else { 1.0 };
            if sum > 0.0 {
                sum
            } else {
                0.0
            }
        })
    }
}

impl Operator for Oscillate {
    type State = ();

    fn access(&self) -> Access {
        let writes = if self.offset { self.field.set() | Attribute::PREVIOUS_POSITION.set() } else { self.field.set() };
        Access { writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let push = self.push(cx.time.current, strength * cx.time.dt);
        let before = self.offset && self.field == Attribute::POSITION;
        for i in 0..cx.particles.lanes() {
            let v = self.add_to(cx.particles.vector(self.field, i), push);
            cx.particles.set_vector(self.field, i, v);
            if before {
                let v = math::add(cx.particles.vector(Attribute::PREVIOUS_POSITION, i), push);
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(field: Attribute) -> Oscillate {
        Oscillate { field, rate: [4.0, 8.0, 2.0], frequency: [1.0, 2.0, 0.0], mult: 2.0, add: 0.5, offset: false }
    }

    // 1CB2C0 to 1CB450: the phase is mult * time + add, each axis with its own frequency; the wave has a period of 2.
    #[test]
    fn each_axis_has_its_own_wave() {
        let o = op(Attribute::POSITION);
        assert_eq!(o.push(0.0, 0.5), [2.0, 0.0, 0.0]);
        assert_eq!(o.push(0.25, 0.5), [0.0, 0.0, 0.0]);
        assert_eq!(o.push(-0.125, 0.5), [1.5, 4.0, 0.0]);
    }

    // 1CB4C8: only the colour fields are kept between 0 and 1.
    #[test]
    fn a_colour_stays_in_range() {
        assert_eq!(op(Attribute::TINT).add_to([0.5, 0.5, f32::NAN], [1.0, -1.0, 0.0]), [1.0, 0.0, 1.0]);
        assert_eq!(op(Attribute::POSITION).add_to([0.5, 0.5, 0.0], [1.0, -1.0, 0.0]), [1.5, -0.5, 0.0]);
    }

    #[test]
    fn no_time_step_adds_nothing() {
        assert_eq!(op(Attribute::POSITION).push(0.3, 0.0), [0.0; 3]);
    }
}
