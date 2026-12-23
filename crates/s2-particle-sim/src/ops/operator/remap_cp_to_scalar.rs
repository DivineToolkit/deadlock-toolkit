// Turns one part of a control point's position into a number of every particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_RemapCPtoScalar", list: List::Operators, engine: &[0x1FF3B0, 0x1FF370, 0x1FF3A0, 0x1FF260], notes: &[], build };

struct Remap {
    point: usize,
    /// Which part of the position.
    part: usize,
    field: Attribute,
    input: [f32; 2],
    output: [f32; 2],
    /// The window of creation times; -1 at either end takes every particle.
    window: [f32; 2],
    /// Seconds to reach a value that changed; 0 takes it at once.
    rate: f32,
    method: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if !matches!(field.kind(), AttributeKind::Float | AttributeKind::Int) {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let point = usize::try_from(b.int("m_nCPInput")?).unwrap_or(usize::MAX);
    let part = b.int("m_nField")?.clamp(0, 2) as usize;
    let input = [b.float("m_flInputMin")?, b.float("m_flInputMax")?];
    let mut output = [b.float("m_flOutputMin")?, b.float("m_flOutputMax")?];
    // The two alphas clamp the ends of the range, not the result.
    if matches!(field, Attribute::ALPHA | Attribute::ALPHA2) {
        output = output.map(math::saturate);
    }
    let window = [b.float("m_flStartTime")?, b.float("m_flEndTime")?];
    let rate = b.float("m_flInterpRate")?;
    let method = b.choice("m_nSetMethod")?;
    Ok(Built::operator(Remap { point, part, field, input, output, window, rate, method }))
}

/// The value last seen and when it was seen first.
#[derive(Debug, Clone, Copy)]
struct Seen {
    value: f32,
    since: f32,
}

impl Default for Seen {
    fn default() -> Self {
        Seen { value: f32::MIN_POSITIVE, since: 0.0 }
    }
}

impl Remap {
    fn mapped(&self, value: f32) -> f32 {
        let [low, high] = self.input;
        let [from, to] = self.output;
        if low == high {
            return if value - high >= 0.0 { to } else { from };
        }
        let part = (value - low) / (high - low);
        let part = if part > 0.0 { part } else { 0.0 };
        let part = if part < 1.0 { part } else { 1.0 };
        part * (to - from) + from
    }

    fn takes(&self, born: f32) -> bool {
        let [start, end] = self.window;
        !(start > born || born >= end) || start == -1.0 || end == -1.0
    }

    /// How far the way to a changed value has gone. The end is that of the value before.
    fn way(&self, seen: &mut Seen, value: f32, now: f32) -> f32 {
        if seen.value == f32::MIN_POSITIVE {
            // Its negative is never taken for the value again.
            seen.value = -value;
            return 1.0;
        }
        let end = self.rate + seen.since;
        if seen.value != value || now > end {
            *seen = Seen { value, since: now };
        }
        if seen.since == end {
            return if now - end >= 0.0 { 1.0 } else { 0.0 };
        }
        let part = (now - seen.since) / (end - seen.since);
        let part = if part > 0.0 { part } else { 0.0 };
        let part = if part < 1.0 { part } else { 1.0 };
        part + 0.0
    }

    fn result(&self, mapped: f32, current: f32, initial: f32, dt: f32, way: f32) -> f32 {
        let v = match self.method {
            1 => initial * mapped,
            2 => initial + mapped,
            3 => mapped * dt + current,
            4 => current * mapped,
            5 => current + mapped,
            _ => mapped,
        };
        if self.rate > 0.0 {
            (v - current) * way + current
        } else {
            v
        }
    }

    fn scales(&self) -> bool {
        matches!(self.method, 1 | 2)
    }

    /// The engine reads a whole number's bits as they are.
    fn bits(&self, cell: f32, whole: i32) -> f32 {
        if self.field.kind() == AttributeKind::Int {
            f32::from_bits(whole as u32)
        } else {
            cell
        }
    }
}

impl Operator for Remap {
    type State = Seen;

    fn access(&self) -> Access {
        Access { writes: self.field.set(), initial: if self.scales() { self.field.set() } else { AttributeSet::EMPTY }, ..Access::default() }
    }

    // It keeps what it saw.
    fn restart(&self, _: &mut Seen, _: &mut StepCx) {}

    fn run(&self, seen: &mut Seen, cx: &mut StepCx, _strength: f32) {
        let value = cx.points.get(self.point).position[self.part];
        let now = cx.time.current;
        let way = if self.rate > 0.0 { self.way(seen, value, now) } else { 0.0 };
        let mapped = self.mapped(value);
        let dt = cx.time.dt;
        for i in 0..cx.particles.len() {
            if !self.takes(cx.particles.float(Attribute::CREATION_TIME, i)) {
                continue;
            }
            let current = self.bits(cx.particles.float(self.field, i), cx.particles.int(self.field, i));
            let initial = if self.scales() {
                let cell = cx.particles.initial(self.field, i);
                match cell {
                    Cell::Int(v) => self.bits(v as f32, v),
                    _ => cx.particles.initial_float(self.field, i),
                }
            } else {
                0.0
            };
            let v = self.result(mapped, current, initial, dt, way);
            if self.field.kind() == AttributeKind::Int {
                cx.particles.set(self.field, i, Cell::Int(math::truncate(v)));
            } else {
                cx.particles.set_float(self.field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remap(method: i64) -> Remap {
        Remap { point: 0, part: 0, field: Attribute::RADIUS, input: [10.0, 30.0], output: [2.0, 6.0], window: [-1.0, -1.0], rate: 0.0, method }
    }

    // 1FF622 to 1FF6AE
    #[test]
    fn the_value_is_taken_between_the_two_ranges() {
        assert_eq!([0.0, 10.0, 20.0, 30.0, 90.0].map(|v| remap(0).mapped(v)), [2.0, 2.0, 4.0, 6.0, 6.0]);
        let point = Remap { input: [10.0, 10.0], ..remap(0) };
        assert_eq!([point.mapped(9.0), point.mapped(10.0)], [2.0, 6.0]);
    }

    // 1FF6C2
    #[test]
    fn each_method() {
        let all = [0, 1, 2, 3, 4, 5].map(|m| remap(m).result(4.0, 10.0, 3.0, 0.5, 0.0));
        assert_eq!(all, [4.0, 12.0, 7.0, 12.0, 40.0, 14.0]);
    }

    // 1FF597 to 1FF5C6
    #[test]
    fn the_window_is_in_creation_times() {
        let windowed = Remap { window: [1.0, 2.0], ..remap(0) };
        assert_eq!([0.5, 1.0, 1.5, 2.0].map(|t| windowed.takes(t)), [false, true, true, false]);
        // One open end lets every particle through.
        assert!(Remap { window: [1.0, -1.0], ..remap(0) }.takes(0.5));
    }

    // 1FF486 to 1FF509
    #[test]
    fn a_changed_value_is_approached() {
        let slow = Remap { rate: 2.0, ..remap(0) };
        let mut seen = Seen::default();
        assert_eq!(slow.way(&mut seen, 5.0, 0.5), 1.0);
        // The second look finds another value: the one stored is its negative.
        assert_eq!(slow.way(&mut seen, 5.0, 1.0), 0.0);
        assert_eq!(slow.way(&mut seen, 5.0, 2.0), 0.5);
        assert_eq!(slow.result(4.0, 10.0, 0.0, 0.5, 0.25), 8.5);
    }

    #[test]
    fn what_is_no_number_maps_to_the_low_end() {
        assert_eq!(remap(0).mapped(f32::NAN), 2.0);
    }
}
