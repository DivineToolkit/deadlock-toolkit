// Sets a number of each new particle from how many particles it has seen.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_RemapParticleCountToScalar", list: List::Initializers, engine: &[0x14CFD0, 0x14CF00, 0x14CEE0], notes: &[], build };

struct Remap {
    field: Attribute,
    input: [i32; 2],
    /// A control point and the component of its position that scales the input range.
    scale: Option<(usize, usize)>,
    output: [f32; 2],
    method: i64,
    active_range: bool,
    invert: bool,
    wrap: bool,
    bias: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() == AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let input = [b.int("m_nInputMin")?, b.int("m_nInputMax")?];
    let point = b.int("m_nScaleControlPoint")?.clamp(-1, 64);
    let axis = b.int("m_nScaleControlPointField")?.clamp(-1, 2);
    let mut output = [b.float("m_flOutputMin")?, b.float("m_flOutputMax")?];
    if field == Attribute::ALPHA || field == Attribute::ALPHA2 {
        output = output.map(math::saturate);
    }
    Ok(Built::initializer(Remap {
        field,
        input,
        scale: usize::try_from(point).ok().zip(usize::try_from(axis).ok()),
        output,
        method: b.choice("m_nSetMethod")?,
        active_range: b.bool("m_bActiveRange")?,
        invert: b.bool("m_bInvert")?,
        wrap: b.bool("m_bWrap")?,
        bias: b.float("m_flRemapBias")?,
    }))
}

impl Remap {
    /// The input range with `count` particles alive.
    fn range(&self, count: i32, scale: Option<f32>) -> [i32; 2] {
        let [min, max] = self.input;
        let range = if self.invert { [max, min].map(|v| count.wrapping_sub(v).wrapping_sub(1)) } else { [min, max] };
        match scale {
            Some(s) => range.map(|v| truncate(v as f32 * s)),
            None => range,
        }
    }

    fn value(&self, n: i32, [min, max]: [i32; 2]) -> f32 {
        let [low, high] = self.output;
        let (n, min, max) = (n as f32, min as f32, max as f32);
        let mut v = high;
        if min == max {
            if n - max < 0.0 {
                v = low;
            }
        } else {
            v = math::saturate((n - min) / (max - min)) * (high - low) + low;
        }
        if self.bias != 0.5 {
            v = biased(v, self.bias);
        }
        v
    }

    fn result(&self, v: f32, current: f32, dt: f32) -> f32 {
        match self.method {
            1 | 4 => current * v,
            2 | 5 => current + v,
            3 => v * dt + current,
            _ => v,
        }
    }
}

// `3649C0`
fn biased(v: f32, bias: f32) -> f32 {
    let v = math::saturate(v);
    let bias = if bias >= f32::MIN_POSITIVE { bias.min(1.0) } else { f32::MIN_POSITIVE };
    v / ((1.0 / bias - 2.0) * (1.0 - v) + 1.0)
}

impl Initializer for Remap {
    /// The particles seen so far.
    type State = i32;

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, seen: &mut i32, cx: &mut StepCx, new: Range<usize>) {
        let scale = self.scale.map(|(point, axis)| cx.points.get(point).position.get(axis).copied().unwrap_or(0.0));
        let range = self.range(cx.particles.len() as i32, scale);
        let [min, max] = range;
        if self.active_range && *seen > max {
            return;
        }
        for i in new {
            if !self.active_range || (*seen >= min && *seen <= max) {
                let whole = self.field.kind() == AttributeKind::Int;
                // The engine takes a whole number's bits for a float here.
                let current = if whole { f32::from_bits(cx.particles.int(self.field, i) as u32) } else { cx.particles.float(self.field, i) };
                let out = self.result(self.value(*seen, range), current, cx.time.dt);
                cx.particles.set(self.field, i, if whole { Cell::Int(truncate(out)) } else { Cell::Float(out) });
            }
            *seen = seen.wrapping_add(1);
            if self.wrap && *seen > max {
                *seen = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remap() -> Remap {
        Remap {
            field: Attribute::RADIUS,
            input: [2, 6],
            scale: None,
            output: [10.0, 30.0],
            method: 0,
            active_range: false,
            invert: false,
            wrap: false,
            bias: 0.5,
        }
    }

    // 14D157
    #[test]
    fn the_count_is_mapped_and_held_in_the_range() {
        let r = remap();
        assert_eq!([0, 2, 3, 4, 6, 9].map(|n| r.value(n, r.input)), [10.0, 10.0, 15.0, 20.0, 30.0, 30.0]);
        // Turned round, the range may run down.
        assert_eq!(r.value(3, [6, 2]), 25.0);
        // An empty range is a step at its end.
        assert_eq!([3, 4, 5].map(|n| r.value(n, [4, 4])), [10.0, 30.0, 30.0]);
    }

    // 14D000, 14D06E
    #[test]
    fn the_range_turns_round_the_count_and_scales_to_whole_numbers() {
        let r = Remap { invert: true, ..remap() };
        assert_eq!(r.range(10, None), [3, 7]);
        assert_eq!(r.range(10, Some(1.5)), [4, 10]);
        assert_eq!(remap().range(10, Some(-0.9)), [-1, -5]);
    }

    // 3649C0, 14D1CB
    #[test]
    fn bias_and_set_methods() {
        // 0.5 / ((1 / 0.25 - 2) * 0.5 + 1), and a biased value is held in 0 to 1.
        assert_eq!(Remap { bias: 0.25, output: [0.0, 1.0], ..remap() }.value(4, [2, 6]), 0.25);
        assert_eq!(Remap { bias: 0.25, ..remap() }.value(4, [2, 6]), 1.0);
        assert_eq!([biased(0.5, 0.25), biased(0.5, 0.75), biased(2.0, 0.25)], [0.25, 0.75, 1.0]);
        let with = |method| Remap { method, ..remap() }.result(3.0, 8.0, 0.5);
        assert_eq!([0, 1, 2, 3, 4, 5, 6].map(with), [3.0, 24.0, 11.0, 9.5, 24.0, 11.0, 3.0]);
    }
}
