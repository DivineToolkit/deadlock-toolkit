// Remaps one component of a control point's position into a component of another's.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RemapCPtoCP", list: List::PreEmission, engine: &[0x288A70, 0x279700], notes: &[], build };

struct Remap {
    input: usize,
    output: usize,
    input_field: usize,
    /// Above 3 nothing is written; 3 only counts the point as moved.
    output_field: i32,
    input_min: f32,
    input_max: f32,
    output_min: f32,
    output_max: f32,
    /// Takes how fast the component changes instead of the component.
    derivative: bool,
    rate: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let index = |b: &mut Build<'_>, name: &str, below: usize| {
        let v = b.int(name)?;
        usize::try_from(v).ok().filter(|&i| i < below).ok_or_else(|| BuildError(Reason::Field { field: format!("{name} = {v}") }))
    };
    Ok(Built::operator(Remap {
        input: index(b, "m_nInputControlPoint", 64)?,
        output: index(b, "m_nOutputControlPoint", 64)?,
        input_field: index(b, "m_nInputField", 3)?,
        output_field: b.int("m_nOutputField")?,
        input_min: b.float("m_flInputMin")?,
        input_max: b.float("m_flInputMax")?,
        output_min: b.float("m_flOutputMin")?,
        output_max: b.float("m_flOutputMax")?,
        derivative: b.bool("m_bDerivative")?,
        rate: b.float("m_flInterpRate")?,
    }))
}

impl Remap {
    fn remap(&self, v: f32) -> f32 {
        if self.input_min == self.input_max {
            return if v - self.input_max >= 0.0 { self.output_max } else { self.output_min };
        }
        let share = math::saturate((v - self.input_min) / (self.input_max - self.input_min));
        share * (self.output_max - self.output_min) + self.output_min
    }

    /// The new number, from the one the engine takes as the old: the output point's at the input's field.
    fn blend(&self, value: f32, old: f32) -> f32 {
        if self.rate == 1.0 {
            return value;
        }
        math::saturate(self.rate) * (value - old) + old
    }
}

impl Operator for Remap {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let mut value = cx.points.get(self.input).position[self.input_field];
        if self.derivative {
            let dt = cx.time.dt;
            if dt <= 0.0 || dt.is_nan() {
                return;
            }
            value = (value - cx.points.previous(self.input).position[self.input_field]) / dt;
        }
        let value = self.blend(self.remap(value), cx.points.get(self.output).position[self.input_field]);
        if let Ok(component) = usize::try_from(self.output_field) {
            cx.place_point_component(self.output, component, |_| value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remap(input_min: f32, input_max: f32, rate: f32) -> Remap {
        let (output_min, output_max) = (10.0, 20.0);
        Remap { input: 0, output: 1, input_field: 0, output_field: 0, input_min, input_max, output_min, output_max, derivative: false, rate }
    }

    // 288AF9 to 288B58
    #[test]
    fn clamps_into_the_output() {
        let r = remap(0.0, 4.0, 1.0);
        assert_eq!([r.remap(-1.0), r.remap(1.0), r.remap(9.0)], [10.0, 12.5, 20.0]);
    }

    #[test]
    fn a_range_of_nothing_is_a_step() {
        let r = remap(2.0, 2.0, 1.0);
        assert_eq!([r.remap(1.0), r.remap(2.0), r.remap(f32::NAN)], [10.0, 20.0, 10.0]);
    }

    // 288B5C to 288BB1
    #[test]
    fn the_rate_is_a_share_of_the_way() {
        assert_eq!(remap(0.0, 1.0, 1.0).blend(8.0, 4.0), 8.0);
        assert_eq!(remap(0.0, 1.0, 0.25).blend(8.0, 4.0), 5.0);
        assert_eq!(remap(0.0, 1.0, 7.0).blend(8.0, 4.0), 8.0);
        assert_eq!(remap(0.0, 1.0, -1.0).blend(8.0, 4.0), 4.0);
    }
}
