// Writes how fast a control point moves, remapped, into one part of another point's position.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_RemapSpeedtoCP", list: List::PreEmission, engine: &[0x279A30, 0x279700, 0x2799F0], notes: &[], build };

struct SpeedToPoint {
    input: usize,
    /// None when nothing is written: no output point, or the input point itself.
    output: Option<usize>,
    field: i64,
    input_min: f32,
    input_max: f32,
    output_min: f32,
    output_max: f32,
    /// How much the velocity changed since the step before, in place of the speed.
    change: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let input: i64 = b.int("m_nInControlPointNumber")?.into();
    let output: i64 = b.int("m_nOutControlPointNumber")?.into();
    let field = b.int("m_nField")?.into();
    let input_min = b.float("m_flInputMin")?;
    let input_max = b.float("m_flInputMax")?;
    let output_min = b.float("m_flOutputMin")?;
    let output_max = b.float("m_flOutputMax")?;
    let change = b.bool("m_bUseDeltaV")?;
    let output = usize::try_from(output).ok().filter(|_| output != input);
    let input = input.clamp(0, 63) as usize;
    Ok(Built::operator(SpeedToPoint { input, output, field, input_min, input_max, output_min, output_max, change }))
}

impl SpeedToPoint {
    fn remap(&self, speed: f32) -> f32 {
        if self.input_min == self.input_max {
            return if speed - self.input_max < 0.0 { self.output_min } else { self.output_max };
        }
        let share = math::saturate((speed - self.input_min) / (self.input_max - self.input_min));
        share * (self.output_max - self.output_min) + self.output_min
    }
}

impl Operator for SpeedToPoint {
    /// The velocity of the step before.
    type State = Vec3;

    fn access(&self) -> Access {
        Access::default()
    }

    // The engine starts over from the point's position here.
    fn restart(&self, last: &mut Vec3, cx: &mut StepCx) {
        *last = cx.points.get(self.input).position;
    }

    // The strength is not asked.
    fn run(&self, last: &mut Vec3, cx: &mut StepCx, _strength: f32) {
        let dt = cx.time.dt;
        let (Some(output), true) = (self.output, self.field >= 0 && dt > 0.0) else { return };
        let moved = math::sub(cx.points.get(self.input).position, cx.points.previous(self.input).position);
        // The engine adds the squares of y and z first.
        let length = |[x, y, z]: Vec3| ((y * y + z * z) + x * x).sqrt();
        let speed = if self.change {
            let velocity = math::scale(moved, 1.0 / dt);
            let speed = length(math::sub(velocity, *last));
            *last = velocity;
            speed
        } else {
            length(moved) / dt
        };
        if self.field > 3 {
            return;
        }
        let value = self.remap(speed);
        let mut position = cx.points.get(output).position;
        // Field 3 writes the point as it is, to the systems below too.
        if let Some(part) = position.get_mut(self.field as usize) {
            *part = value;
        }
        cx.place_point(output, position);
    }
}
