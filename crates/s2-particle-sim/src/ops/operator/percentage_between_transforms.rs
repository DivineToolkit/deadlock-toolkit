// Turns how far each particle is along the way between two transforms into a number.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_PercentageBetweenTransforms", list: List::Operators, engine: &[0x1E7160, 0x1E70F0, 0x1E6FA0, 0x367490], notes: &[], build };

struct Along {
    field: Attribute,
    input: [f32; 2],
    output: [f32; 2],
    start: TransformValue,
    end: TransformValue,
    method: i64,
    /// Only shares inside the input range are written.
    active_range: bool,
    /// The share is of the distance from the start, not of the line.
    radial: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let mut output = [b.float("m_flOutputMin")?, b.float("m_flOutputMax")?];
    if field == Attribute::ALPHA || field == Attribute::ALPHA2 {
        output = output.map(math::saturate);
    }
    Ok(Built::operator(Along {
        field,
        input: [b.float("m_flInputMin")?, b.float("m_flInputMax")?],
        output,
        start: b.transform("m_TransformStart")?,
        end: b.transform("m_TransformEnd")?,
        method: b.choice("m_nSetMethod")?,
        active_range: b.bool("m_bActiveRange")?,
        radial: b.bool("m_bRadialCheck")?,
    }))
}

impl Along {
    fn share(&self, at: Vec3, start: Vec3, end: Vec3) -> f32 {
        if self.radial {
            let [x, y, z] = math::sub(start, end);
            let whole = ((y * y + z * z) + x * x).sqrt() + f32::EPSILON;
            let [x, y, z] = math::sub(start, at);
            let part = ((y * y + z * z) + x * x).sqrt() + f32::EPSILON;
            return 1.0 / (whole / part);
        }
        let d = math::sub(end, start);
        let length = (d[1] * d[1] + d[0] * d[0]) + d[2] * d[2];
        if length < 1e-5 {
            return 0.0;
        }
        let at = (d[2] * at[2] + d[1] * at[1]) + d[0] * at[0];
        let start = (d[2] * start[2] + d[1] * start[1]) + d[0] * start[0];
        (at - start) / length
    }

    /// The new value, or none where the particle keeps its own.
    fn value(&self, share: f32, current: f32, initial: f32, dt: f32) -> Option<f32> {
        let [low, high] = self.input;
        if self.active_range && !(low <= share && share <= high) {
            return None;
        }
        let q = (share - low) / if low == high { 1.0 } else { high - low };
        // What is not a number passes.
        let q = if 1.0 < q { 1.0 } else { q };
        let q = if 0.0 > q { 0.0 } else { q };
        let v = (self.output[1] - self.output[0]) * q + self.output[0];
        Some(match self.method {
            1 => v * initial,
            2 => v + initial,
            3 => v * dt + current,
            4 => v * current,
            5 => v + current,
            _ => v,
        })
    }
}

impl Operator for Along {
    type State = ();

    fn access(&self) -> Access {
        let initial = if matches!(self.method, 1 | 2) { self.field.set() } else { AttributeSet::EMPTY };
        Access { reads: Attribute::POSITION.set(), writes: self.field.set(), initial, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let start = self.start.at(&cx.points, &cx.time, cx.time.current).position;
        let end = self.end.at(&cx.points, &cx.time, cx.time.current).position;
        for i in 0..cx.particles.lanes() {
            let share = self.share(cx.particles.vector(Attribute::POSITION, i), start, end);
            let current = cx.particles.float(self.field, i);
            let initial = if matches!(self.method, 1 | 2) { cx.particles.initial_float(self.field, i) } else { 0.0 };
            if let Some(v) = self.value(share, current, initial, cx.time.dt) {
                cx.particles.set_float(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn along(radial: bool) -> Along {
        Along {
            field: Attribute::RADIUS,
            input: [0.0, 1.0],
            output: [2.0, 10.0],
            start: TransformValue::Point { index: 0, use_orientation: false },
            end: TransformValue::Point { index: 1, use_orientation: false },
            method: 0,
            active_range: false,
            radial,
        }
    }

    // 180367490: the share of the line, whatever lies beside it.
    #[test]
    fn the_share_of_the_line() {
        let a = along(false);
        assert_eq!(a.share([2.0, 7.0, 0.0], [0.0; 3], [8.0, 0.0, 0.0]), 0.25);
        assert_eq!(a.share([2.0, 0.0, 0.0], [1.0; 3], [1.0; 3]), 0.0);
        assert_eq!(a.value(0.25, 0.0, 0.0, 0.0), Some(4.0));
        assert_eq!(a.value(3.0, 0.0, 0.0, 0.0), Some(10.0));
    }

    // 1801E7343: by distance, a particle to the side counts.
    #[test]
    fn the_share_of_the_distance() {
        let got = along(true).share([0.0, 4.0, 0.0], [0.0; 3], [8.0, 0.0, 0.0]);
        assert!((got - 0.5).abs() < 1e-6);
    }

    #[test]
    fn an_active_range_leaves_the_rest() {
        let a = Along { active_range: true, method: 5, ..along(false) };
        assert_eq!(a.value(1.5, 1.0, 0.0, 0.0), None);
        assert_eq!(a.value(0.5, 1.0, 0.0, 0.0), Some(7.0));
    }
}
