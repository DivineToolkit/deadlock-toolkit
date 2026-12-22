// Turns a particle's speed into one of its numbers.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RemapSpeed", list: List::Operators, engine: &[0x1D2A30, 0x1D2A00, 0x1D29A0], notes: &[], build };

struct Remap {
    field: Attribute,
    input: [f32; 2],
    output: [f32; 2],
    method: i64,
    /// Takes the distance of a step for the speed.
    ignore_delta: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let input = [b.float("m_flInputMin")?, b.float("m_flInputMax")?].map(|v| v.max(0.001));
    let mut output = [b.float("m_flOutputMin")?, b.float("m_flOutputMax")?];
    // The two alphas clamp the ends of the range, not the result.
    if matches!(field, Attribute::ALPHA | Attribute::ALPHA2) {
        output = output.map(math::saturate);
    }
    let method = b.choice("m_nSetMethod")?;
    Ok(Built::operator(Remap { field, input, output, method, ignore_delta: b.bool("m_bIgnoreDelta")? }))
}

impl Remap {
    fn remapped(&self, speed: f32) -> f32 {
        let [low, high] = self.input;
        let span = if high == low { 1.0 } else { high - low };
        math::saturate((speed - low) / span) * (self.output[1] - self.output[0]) + self.output[0]
    }

    fn result(&self, value: f32, current: f32, initial: f32, dt: f32, strength: f32) -> f32 {
        let v = match self.method {
            1 => value * initial,
            2 => value + initial,
            3 => value * dt + current,
            4 => value * current,
            5 => value + current,
            _ => value,
        };
        (v - current) * strength + current
    }

    fn scales(&self) -> bool {
        matches!(self.method, 1 | 2)
    }
}

impl Operator for Remap {
    type State = ();

    fn access(&self) -> Access {
        Access {
            reads: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(),
            writes: self.field.set(),
            initial: if self.scales() { self.field.set() } else { AttributeSet::EMPTY },
            ..Access::default()
        }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let dt = cx.time.dt;
        let per = if self.ignore_delta { 1.0 } else { dt };
        // Without a step the engine would write what is no number.
        if per == 0.0 {
            return;
        }
        for i in 0..cx.particles.lanes() {
            let now = cx.particles.vector(Attribute::POSITION, i);
            let before = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
            let [x, y, z] = math::sub(now, before);
            let value = self.remapped(((z * z + y * y) + x * x).sqrt() / per);
            let current = cx.particles.float(self.field, i);
            let initial = if self.scales() { cx.particles.initial_float(self.field, i) } else { 0.0 };
            cx.particles.set_float(self.field, i, self.result(value, current, initial, dt, strength));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remap(method: i64) -> Remap {
        Remap { field: Attribute::RADIUS, input: [10.0, 30.0], output: [2.0, 6.0], method, ignore_delta: false }
    }

    // 1D2BD0 to 1D2C50
    #[test]
    fn the_speed_is_taken_between_the_two_ranges() {
        assert_eq!([0.0, 10.0, 20.0, 30.0, 90.0].map(|v| remap(0).remapped(v)), [2.0, 2.0, 4.0, 6.0, 6.0]);
        // A range without width takes the difference itself.
        let point = Remap { input: [10.0, 10.0], ..remap(0) };
        assert_eq!([point.remapped(10.25), point.remapped(12.0)], [3.0, 6.0]);
    }

    // 1D2C6E: value 4, current 10, initial 3, half a second.
    #[test]
    fn each_method() {
        let all = [0, 1, 2, 3, 4, 5].map(|m| remap(m).result(4.0, 10.0, 3.0, 0.5, 1.0));
        assert_eq!(all, [4.0, 12.0, 7.0, 12.0, 40.0, 14.0]);
    }

    #[test]
    fn strength_mixes_with_the_current_value() {
        assert_eq!(remap(0).result(4.0, 10.0, 0.0, 0.5, 0.25), 8.5);
        assert_eq!(remap(0).result(4.0, 10.0, 0.0, 0.5, 0.0), 10.0);
    }
}
