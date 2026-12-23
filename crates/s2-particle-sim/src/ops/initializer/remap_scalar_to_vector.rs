// Gives new particles a vector remapped from one of their numbers; a position is counted from a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_RemapScalarToVector", list: List::Initializers, engine: &[0x14E5B0, 0x14E580, 0x3649C0, 0xC23E0, 0x3730D0], notes: &[], build };

struct Remap {
    from: Attribute,
    field: Attribute,
    input: [f32; 2],
    output: [Vec3; 2],
    /// The times of birth that count; -1 at either end lets every particle through.
    times: [f32; 2],
    method: i64,
    point: usize,
    /// Whether a position is on the point's axes.
    local: bool,
    bias: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let from = b.attribute("m_nFieldInput")?;
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let input = [b.float("m_flInputMin")?, b.float("m_flInputMax")?];
    let output = [b.vector("m_vecOutputMin")?, b.vector("m_vecOutputMax")?];
    Ok(Built::initializer(Remap {
        from,
        field,
        input,
        output,
        times: [b.float("m_flStartTime")?, b.float("m_flEndTime")?],
        method: b.choice("m_nSetMethod")?,
        point: b.int("m_nControlPointNumber")?.clamp(0, 63) as usize,
        local: b.bool("m_bLocalCoords")?,
        bias: b.float("m_flRemapBias")?,
    }))
}

/// The engine's bias of a number between 0 and 1.
fn biased(v: f32, bias: f32) -> f32 {
    let v = math::saturate(v);
    let k = if bias >= f32::MIN_POSITIVE { bias.min(1.0) } else { f32::MIN_POSITIVE };
    v / ((1.0 / k - 2.0) * (1.0 - v) + 1.0)
}

/// A value put together with what is there.
fn joined(method: i64, value: Vec3, current: Vec3, dt: f32) -> Vec3 {
    std::array::from_fn(|k| match method {
        1 | 4 => value[k] * current[k],
        2 | 5 => value[k] + current[k],
        3 => dt * value[k] + current[k],
        _ => value[k],
    })
}

/// A point on a control point's axes, in the world.
fn placed(p: &ControlPoint, [x, y, z]: Vec3) -> Vec3 {
    std::array::from_fn(|k| (p.forward[k] * x + p.up[k] * z) + (p.left[k] * y + p.position[k]))
}

impl Remap {
    fn remapped(&self, x: f32) -> Vec3 {
        let [near, far] = self.input;
        let [low, high] = self.output;
        std::array::from_fn(|k| {
            let v = if near == far {
                if x - far < 0.0 {
                    low[k]
                } else {
                    high[k]
                }
            } else {
                math::saturate((x - near) / (far - near)) * (high[k] - low[k]) + low[k]
            };
            if self.bias == 0.5 {
                v
            } else {
                biased(v, self.bias)
            }
        })
    }

    fn counts(&self, born: f32) -> bool {
        let [start, end] = self.times;
        (start <= born && born < end) || start == -1.0 || end == -1.0
    }

    /// Adds to a vector that is no position. Unlike the others, the sum over time is that of what is there.
    fn added(&self, value: Vec3, current: Vec3, dt: f32) -> Vec3 {
        if self.method == 3 {
            std::array::from_fn(|k| dt * current[k] + value[k])
        } else {
            joined(self.method, value, current, dt)
        }
    }
}

impl Initializer for Remap {
    type State = ();

    fn access(&self) -> Access {
        let writes = self.field.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads: self.from.set(), writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let (dt, since) = (cx.time.dt, cx.time.restarted);
        for i in new {
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            if !self.counts((born - since).max(0.0)) {
                continue;
            }
            let x = if self.from == Attribute::CREATION_TIME {
                (born - since).max(0.0)
            } else if self.from.kind() == AttributeKind::Vector {
                cx.particles.vector(self.from, i)[0]
            } else {
                cx.particles.float(self.from, i)
            };
            let value = self.remapped(x);
            let current = cx.particles.vector(self.field, i);
            if self.field != Attribute::POSITION {
                let value = self.added(value, current, dt);
                cx.particles.set_vector(self.field, i, value);
                continue;
            }
            let previous = cx.particles.vector(Attribute::PREVIOUS_POSITION, i);
            let [position, previous] = if self.local {
                let frame = cx.points.born_at_frame(self.point, &cx.time, born);
                let at = joined(self.method, placed(&frame, value), current, dt);
                [at, at]
            } else {
                let at = math::add(cx.points.born_at_frame(self.point, &cx.time, born).position, value);
                [joined(self.method, at, current, dt), joined(self.method, at, previous, dt)]
            };
            cx.particles.set_vector(Attribute::POSITION, i, position);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, previous);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remap(input: [f32; 2], method: i64) -> Remap {
        Remap {
            from: Attribute::RADIUS,
            field: Attribute::NORMAL,
            input,
            output: [[0.0, 10.0, 4.0], [1.0, 20.0, -4.0]],
            times: [-1.0; 2],
            method,
            point: 0,
            local: false,
            bias: 0.5,
        }
    }

    // 18014E6C0 to 18014E826
    #[test]
    fn one_number_gives_all_three_parts() {
        let r = remap([10.0, 30.0], 0);
        assert_eq!(r.remapped(15.0), [0.25, 12.5, 2.0]);
        assert_eq!([r.remapped(0.0), r.remapped(99.0)], r.output);
        // Without a width it steps.
        assert_eq!([remap([5.0; 2], 0).remapped(4.0), remap([5.0; 2], 0).remapped(5.0)], r.output);
    }

    // 18014EC0A to 18014EC89
    #[test]
    fn a_vector_over_time_takes_the_part_of_what_is_there() {
        let value = [1.0, 2.0, 3.0];
        let at = |method| remap([0.0, 1.0], method).added(value, [10.0, 20.0, 30.0], 0.5);
        assert_eq!(at(3), [6.0, 12.0, 18.0]);
        assert_eq!(at(1), [10.0, 40.0, 90.0]);
        assert_eq!(at(2), [11.0, 22.0, 33.0]);
        assert_eq!(at(0), value);
        assert_eq!(joined(3, value, [10.0, 20.0, 30.0], 0.5), [10.5, 21.0, 31.5]);
    }

    // 18014E64A to 18014E690
    #[test]
    fn only_particles_born_between_the_times_count() {
        let r = Remap { times: [1.0, 2.0], ..remap([0.0, 1.0], 0) };
        assert_eq!([0.5, 1.0, 1.9, 2.0].map(|t| r.counts(t)), [false, true, true, false]);
        assert!(Remap { times: [-1.0, 2.0], ..remap([0.0, 1.0], 0) }.counts(9.0));
    }
}
