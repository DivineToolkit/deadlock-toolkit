// Takes a number from its value at creation to a given one over part of a particle's life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_LerpScalar", list: List::Operators, engine: &[0x1D09D0], notes: &[], build };

struct Lerp {
    output: FloatValue,
    field: Attribute,
    time: [f32; 2],
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let output = b.float_input("m_flOutput")?;
    let time = [b.float("m_flStartTime")?, b.float("m_flEndTime")?];
    Ok(Built::operator(Lerp { output, field, time }))
}

impl Lerp {
    /// The part of the life gone by; `None` outside the window.
    fn at(&self, age: f32, life: f32) -> Option<f32> {
        let part = age / (life + f32::EPSILON);
        let outside = self.time[0] > part || part > self.time[1];
        (!outside).then_some(part)
    }

    fn value(&self, part: f32, output: f32, initial: f32) -> f32 {
        let [start, end] = self.time;
        if start == end {
            // A window without length switches over at its end.
            return if part - end >= 0.0 { output } else { initial };
        }
        math::saturate((part - start) / (end - start)) * (output - initial) + initial
    }
}

impl Operator for Lerp {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(), writes: self.field.set(), initial: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let output = self.output.reader(cx);
        // The engine moves through the input only for particles inside the window.
        let mut taken = 0;
        for i in 0..cx.particles.len() {
            let Some(part) = self.at(cx.age(i), cx.particles.float(Attribute::LIFETIME, i)) else { continue };
            let v = self.value(part, output.at(cx, taken), cx.particles.initial_float(self.field, i));
            let current = cx.particles.float(self.field, i);
            cx.particles.set_float(self.field, i, (v - current) * strength + current);
            taken += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lerp(time: [f32; 2]) -> Lerp {
        Lerp { output: 0.0.into(), field: Attribute::RADIUS, time }
    }

    // 1D0F07 to 1D0F1B: both ends belong to the window.
    #[test]
    fn the_window_is_in_parts_of_the_life() {
        let f = lerp([0.25, 0.75]);
        let at = |age| f.at(age, 2.0).is_some();
        assert_eq!([at(0.4), at(0.5), at(1.0), at(1.5), at(1.6)], [false, true, true, true, false]);
    }

    // 1D0F76 to 1D0F98
    #[test]
    fn a_straight_line_from_the_value_at_creation() {
        let f = lerp([0.25, 0.75]);
        assert_eq!([f.value(0.25, 10.0, 2.0), f.value(0.5, 10.0, 2.0), f.value(0.75, 10.0, 2.0)], [2.0, 6.0, 10.0]);
    }

    // 1D0F5C to 1D0F74
    #[test]
    fn a_window_without_length_switches() {
        let f = lerp([0.5, 0.5]);
        assert_eq!([f.value(0.5, 10.0, 2.0), f.value(0.4, 10.0, 2.0)], [10.0, 2.0]);
    }

    #[test]
    fn no_life_is_past_any_window() {
        assert!(lerp([0.0, 1.0]).at(0.1, 0.0).is_none() && lerp([0.0, 1.0]).at(0.0, 0.0).is_some());
    }
}
