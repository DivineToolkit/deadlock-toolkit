// Turns a control point's position into a vector of every particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_RemapCPtoVector", list: List::Operators, engine: &[0x1FFC10, 0x1FFA90, 0x1FFAB0, 0x103750, 0xC23E0, 0x367100], notes: &[], build };

struct Remap {
    point: usize,
    /// The point on whose axes the output range is given.
    local: Option<usize>,
    field: Attribute,
    input: [Vec3; 2],
    output: [Vec3; 2],
    /// The window of creation times; -1 at either end takes every particle.
    window: [f32; 2],
    /// Seconds to reach a value that changed; 0 takes it at once.
    rate: f32,
    method: i64,
    /// For a place: the place before moves along.
    offset: bool,
    /// For a place: the value is a speed to add.
    accelerate: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let point = usize::try_from(b.int("m_nCPInput")?).unwrap_or(usize::MAX);
    let local = usize::try_from(b.int("m_nLocalSpaceCP")?).ok();
    let input = [b.vector("m_vInputMin")?, b.vector("m_vInputMax")?];
    let output = [b.vector("m_vOutputMin")?, b.vector("m_vOutputMax")?];
    let window = [b.float("m_flStartTime")?, b.float("m_flEndTime")?];
    let rate = b.float("m_flInterpRate")?;
    let method = b.choice("m_nSetMethod")?;
    let offset = b.bool("m_bOffset")?;
    let accelerate = b.bool("m_bAccelerate")?;
    Ok(Built::operator(Remap { point, local, field, input, output, window, rate, method, offset, accelerate }))
}

/// The value last seen and when it was seen first.
#[derive(Debug, Clone, Copy)]
struct Seen {
    value: Vec3,
    since: f32,
}

impl Default for Seen {
    fn default() -> Self {
        Seen { value: [f32::MIN_POSITIVE; 3], since: 0.0 }
    }
}

impl Remap {
    fn mapped(&self, value: Vec3, [from, to]: [Vec3; 2]) -> Vec3 {
        let [low, high] = self.input;
        std::array::from_fn(|k| {
            if low[k] == high[k] {
                return if value[k] - high[k] >= 0.0 { to[k] } else { from[k] };
            }
            math::saturate((value[k] - low[k]) / (high[k] - low[k])) * (to[k] - from[k]) + from[k]
        })
    }

    fn takes(&self, born: f32) -> bool {
        let [start, end] = self.window;
        !(start > born || born >= end) || start == -1.0 || end == -1.0
    }

    /// How far the way to a changed value has gone. The end is that of the value before.
    fn way(&self, seen: &mut Seen, value: Vec3, now: f32) -> f32 {
        if seen.value == [f32::MIN_POSITIVE; 3] {
            // Its negative is never taken for the value again.
            seen.value = value.map(|v| -v);
            return 1.0;
        }
        let end = self.rate + seen.since;
        if seen.value != value || now > end {
            *seen = Seen { value, since: now };
        }
        if seen.since == end {
            return if now - end >= 0.0 { 1.0 } else { 0.0 };
        }
        math::saturate((now - seen.since) / (end - seen.since)) + 0.0
    }

    fn result(&self, mapped: Vec3, current: Vec3, initial: Vec3, dt: f32, way: f32) -> Vec3 {
        let v: Vec3 = std::array::from_fn(|k| match self.method {
            1 => mapped[k] * initial[k],
            2 => mapped[k] + initial[k],
            // From the value at creation, not the one now.
            3 => mapped[k] * dt + initial[k],
            // All three by the first part of the value.
            4 => current[0] * mapped[k],
            5 => mapped[k] + current[k],
            _ => mapped[k],
        });
        if self.rate > 0.0 {
            std::array::from_fn(|k| (v[k] - current[k]) * way + current[k])
        } else {
            v
        }
    }

    fn is_shade(&self) -> bool {
        self.field == Attribute::TINT || self.field == Attribute::GLOW
    }

    fn is_place(&self) -> bool {
        self.field == Attribute::POSITION || self.field == Attribute::PREVIOUS_POSITION
    }

    /// What goes to the field and, for a place, to the place before.
    fn placed(&self, v: Vec3, current: Vec3, before: Vec3, dt: f32) -> (Vec3, Option<Vec3>) {
        match (self.accelerate, self.offset) {
            (true, true) => {
                let speed = math::add(v, current);
                (std::array::from_fn(|k| dt * speed[k] + speed[k]), Some(math::add(speed, before)))
            }
            (true, false) => (math::scale(v, dt), None),
            (false, true) => {
                let moved = math::add(v, current);
                (moved, Some(math::add(moved, before)))
            }
            (false, false) => (v, Some(v)),
        }
    }
}

impl Operator for Remap {
    type State = Seen;

    fn access(&self) -> Access {
        let writes = if self.is_place() { self.field.set() | Attribute::PREVIOUS_POSITION.set() } else { self.field.set() };
        let initial = if matches!(self.method, 1 | 2) { self.field.set() } else { AttributeSet::EMPTY };
        Access { reads: Attribute::CREATION_TIME.set(), writes, initial, ..Access::default() }
    }

    // It keeps what it saw.
    fn restart(&self, _: &mut Seen, _: &mut StepCx) {}

    fn run(&self, seen: &mut Seen, cx: &mut StepCx, _strength: f32) {
        let dt = cx.time.dt;
        let now = cx.time.current;
        let mut value = cx.points.get(self.point).position;
        if dt != 0.0 {
            // The way from the frame before, all of it, with its rounding.
            let before = cx.points.previous(self.point).position;
            value = math::add(math::sub(value, before), before);
        }
        let mut output = self.output;
        if let Some(local) = self.local {
            let p = cx.points.born_at_frame(local, &cx.time, now);
            output = output.map(|v| std::array::from_fn(|k| p.up[k] * v[2] + (p.left[k] * v[1] + p.forward[k] * v[0])));
        }
        let way = if self.rate > 0.0 { self.way(seen, value, now) } else { 0.0 };
        let mapped = self.mapped(value, output);
        for i in 0..cx.particles.len() {
            if !self.takes(cx.particles.float(Attribute::CREATION_TIME, i)) {
                continue;
            }
            let current = cx.particles.vector(self.field, i);
            let initial = if matches!(self.method, 1..=3) { cx.particles.initial_vector(self.field, i) } else { [0.0; 3] };
            let v = self.result(mapped, current, initial, dt, way);
            if self.is_shade() {
                let v = v.map(|c| {
                    let c = if c < 1.0 { c } else { 1.0 };
                    if c > 0.0 {
                        c
                    } else {
                        0.0
                    }
                });
                cx.particles.set_vector(self.field, i, v);
            } else if self.is_place() {
                let (v, before) = self.placed(v, current, cx.particles.vector(Attribute::PREVIOUS_POSITION, i), dt);
                cx.particles.set_vector(self.field, i, v);
                if let Some(before) = before {
                    cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, before);
                }
            } else {
                cx.particles.set_vector(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remap(method: i64) -> Remap {
        Remap {
            point: 0,
            local: None,
            field: Attribute::NORMAL,
            input: [[10.0; 3], [30.0, 30.0, 10.0]],
            output: [[2.0; 3], [6.0; 3]],
            window: [-1.0, -1.0],
            rate: 0.0,
            method,
            offset: false,
            accelerate: false,
        }
    }

    // 200005 to 20019A: each axis by its own span; one of no length is a step.
    #[test]
    fn each_axis_is_mapped() {
        let o = remap(0);
        assert_eq!(o.mapped([20.0, 90.0, 10.0], o.output), [4.0, 6.0, 6.0]);
        assert_eq!(o.mapped([0.0, 30.0, 9.0], o.output), [2.0, 6.0, 2.0]);
    }

    // 2001A0 to 200318
    #[test]
    fn each_method() {
        let at = |m| remap(m).result([4.0; 3], [10.0; 3], [3.0; 3], 0.5, 0.0)[0];
        assert_eq!([0, 1, 2, 3, 4, 5].map(at), [4.0, 12.0, 7.0, 5.0, 40.0, 14.0]);
    }

    // 1FFAB0: scaling the current value takes its first part for all three.
    #[test]
    fn scaling_takes_the_first_part() {
        assert_eq!(remap(4).result([1.0, 2.0, 3.0], [10.0, 20.0, 30.0], [0.0; 3], 0.5, 0.0), [10.0, 20.0, 30.0]);
    }

    // 2003E6 to 200512
    #[test]
    fn a_place_takes_the_value_four_ways() {
        let go = |accelerate, offset| Remap { accelerate, offset, ..remap(0) }.placed([1.0; 3], [2.0; 3], [5.0; 3], 0.5);
        assert_eq!(go(false, false), ([1.0; 3], Some([1.0; 3])));
        assert_eq!(go(false, true), ([3.0; 3], Some([8.0; 3])));
        assert_eq!(go(true, false), ([0.5; 3], None));
        assert_eq!(go(true, true), ([4.5; 3], Some([8.0; 3])));
    }

    #[test]
    fn a_changed_point_is_approached() {
        let slow = Remap { rate: 2.0, ..remap(0) };
        let mut seen = Seen::default();
        assert_eq!(slow.way(&mut seen, [5.0; 3], 0.5), 1.0);
        assert_eq!(slow.way(&mut seen, [5.0; 3], 1.0), 0.0);
        assert_eq!(slow.way(&mut seen, [5.0; 3], 1.5), 0.25);
    }
}
