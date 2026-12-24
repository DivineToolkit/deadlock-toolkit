// Holds one chosen particle at a control point until something breaks it loose.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_PinParticleToCP", list: List::Operators, engine: &[0x1E44A0, 0x1E38E0, 0x1E3360, 0x1E3320], notes: &[], build };

struct Pin {
    point: usize,
    offset: VectorValue,
    local: bool,
    /// Which end the number counts from, or that it is taken as it is.
    selection: i64,
    number: FloatValue,
    break_type: i64,
    distance: FloatValue,
    speed: FloatValue,
    age: FloatValue,
    value: FloatValue,
    break_points: [i32; 2],
    interpolation: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    let offset = b.vector_input("m_vecOffset")?;
    let local = b.bool("m_bOffsetLocal")?;
    let selection = b.choice("m_nParticleSelection")?;
    let number = b.float_input("m_nParticleNumber")?;
    let break_type = b.choice("m_nPinBreakType")?;
    let distance = b.float_input("m_flBreakDistance")?;
    let speed = b.float_input("m_flBreakSpeed")?;
    let age = b.float_input("m_flAge")?;
    let value = b.float_input("m_flBreakValue")?;
    let break_points = [b.int("m_nBreakControlPointNumber")?, b.int("m_nBreakControlPointNumber2")?];
    let interpolation = b.float_input("m_flInterpolation")?;
    b.expect_false("m_bRetainInitialVelocity")?;
    Ok(Built::operator(Pin { point, offset, local, selection, number, break_type, distance, speed, age, value, break_points, interpolation }))
}

/// What it remembers from one step to the next.
#[derive(Debug, Clone)]
struct Held {
    broken: bool,
    /// The distance that counts as 1; below 0 before the first measure.
    whole: f32,
    particle: i32,
    /// The particle the distance is measured to.
    other: i32,
    /// The id of the particle held before, when the number counts from the end.
    id: i32,
}

impl Default for Held {
    fn default() -> Held {
        Held { broken: false, whole: -1.0, particle: -1, other: -1, id: -1 }
    }
}

fn length(d: Vec3) -> f32 {
    ((d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]).sqrt()
}

/// Above the limit, or no number at all.
fn past(v: f32, limit: f32) -> bool {
    v.partial_cmp(&limit).is_none_or(std::cmp::Ordering::is_gt)
}

/// The particle the number stands for among `count`.
fn chosen(selection: i64, number: i32, count: i32) -> Option<i32> {
    let last = count - 1;
    match selection {
        0 => Some(if number >= 0 { number.min(last) } else { 0 }),
        1 => {
            let back = count.wrapping_sub(number).wrapping_sub(1);
            Some(if back >= 0 { back.min(last) } else { 0 })
        }
        2 => Some(if number >= -1 { number.min(last) } else { -1 }),
        _ => None,
    }
}

/// The particle at the far end of the measured distance; `None` keeps the one before.
fn partner(break_type: i64, selection: i64, particle: i32, count: i32) -> Option<i32> {
    match break_type {
        0 => Some(if selection != 0 { particle.wrapping_sub(1) } else { particle.wrapping_add(1) }),
        1 => Some(if count.wrapping_sub(particle) <= count / 2 { 0 } else { count - 1 }),
        2 => Some(0),
        3 => Some(count - 1),
        _ => None,
    }
}

impl Pin {
    fn select(&self, held: &mut Held, cx: &mut StepCx) {
        let count = cx.particles.len() as i32;
        let number = math::truncate(self.number.collection(cx));
        if let Some(particle) = chosen(self.selection, number, count) {
            let before = held.particle;
            held.particle = particle;
            if self.selection == 1 {
                // Another particle has come to the place: the one held before is let go.
                let id = cx.particles.int(Attribute::ID, particle.max(0) as usize);
                if id != held.id {
                    let old = (0..count).rev().find(|&i| cx.particles.int(Attribute::ID, i as usize) == held.id);
                    held.id = id;
                    if let Some(old) = old {
                        cx.particles.set_float(Attribute::FORCE_SCALE, old as usize, 1.0);
                    }
                }
            } else if self.selection == 2 && before != -1 && particle != before {
                cx.particles.set_float(Attribute::FORCE_SCALE, before.max(0) as usize, 1.0);
            }
        }
        if let Some(other) = partner(self.break_type, self.selection, held.particle, count) {
            held.other = other;
        }
        held.particle = if held.particle >= -1 { held.particle.min(count) } else { -1 };
        held.other = held.other.clamp(0, count);
    }

    /// The distance the break is measured by, with the particles as they are or as they were created.
    fn measure(&self, held: &Held, cx: &StepCx, initial: bool) -> f32 {
        let place = |i: i32| {
            let i = i.max(0) as usize;
            if initial {
                cx.particles.initial_vector(Attribute::POSITION, i)
            } else {
                cx.particles.vector(Attribute::POSITION, i)
            }
        };
        let here = cx.points.get(self.point).position;
        let to = |point: i32| length(math::sub(here, cx.points.get(point.clamp(0, 63) as usize).position));
        let [one, two] = self.break_points;
        match self.break_type {
            0..=3 => length(math::sub(place(held.particle), place(held.other))),
            5 => {
                let [min, max] = cx.bounds();
                length(math::sub(place(held.particle), math::scale(math::add(max, min), 0.5)))
            }
            6 if one > -1 => to(one),
            7 if one > -1 && two > -1 => to(one).max(to(two)),
            8 if one > -1 && two > -1 => to(one).min(to(two)),
            _ => 0.0,
        }
    }

    fn breaks(&self, held: &mut Held, cx: &mut StepCx) {
        match self.break_type {
            -1 => {}
            9 => {
                let limit = self.speed.collection(cx);
                let moved = length(math::sub(cx.points.get(self.point).position, cx.points.previous(self.point).position));
                let speed = moved / cx.time.dt;
                held.broken |= past(speed, limit);
            }
            10 => held.broken = cx.time.current > self.age.collection(cx),
            11 => held.broken = self.value.collection(cx) >= 1.0,
            _ => {
                let limit = self.distance.collection(cx);
                if limit > -1.0 {
                    if held.whole == -1.0 {
                        held.whole = self.measure(held, cx, true);
                    }
                    let part = self.measure(held, cx, false) / held.whole;
                    held.broken |= past(part, limit);
                }
            }
        }
    }
}

impl Operator for Pin {
    type State = Held;

    fn access(&self) -> Access {
        let both = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        Access {
            reads: Attribute::POSITION.set() | Attribute::ID.set(),
            writes: both | Attribute::FORCE_SCALE.set(),
            initial: both,
            bounds: self.break_type == 5,
            ..Access::default()
        }
    }

    // The strength is not used.
    fn run(&self, held: &mut Held, cx: &mut StepCx, _: f32) {
        if held.broken {
            return;
        }
        self.select(held, cx);
        let Ok(particle) = usize::try_from(held.particle) else { return };
        self.breaks(held, cx);
        cx.particles.set_float(Attribute::FORCE_SCALE, particle, if held.broken { 1.0 } else { 0.0 });
        if held.broken {
            return;
        }
        let offset = self.offset.collection(cx);
        let point = cx.points.get(self.point);
        let target: Vec3 = std::array::from_fn(|k| {
            if self.local {
                ((point.forward[k] * offset[0] + point.left[k] * offset[1]) + point.up[k] * offset[2]) + point.position[k]
            } else {
                offset[k] + point.position[k]
            }
        });
        let part = self.interpolation.reader(cx).at(cx, particle);
        let now = cx.particles.vector(Attribute::POSITION, particle);
        let held_at: Vec3 = std::array::from_fn(|k| (target[k] - now[k]) * part + now[k]);
        cx.particles.set_vector(Attribute::POSITION, particle, held_at);
        cx.particles.set_vector(Attribute::PREVIOUS_POSITION, particle, held_at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1E3D20 to 1E3D90
    #[test]
    fn the_number_counts_from_the_start_or_the_end() {
        assert_eq!([0, 2, 9, -3].map(|n| chosen(0, n, 5)), [Some(0), Some(2), Some(4), Some(0)]);
        assert_eq!([0, 2, 9, -3].map(|n| chosen(1, n, 5)), [Some(4), Some(2), Some(0), Some(4)]);
        assert_eq!([0, 9, -1, -3].map(|n| chosen(2, n, 5)), [Some(0), Some(4), Some(-1), Some(-1)]);
        assert_eq!(chosen(3, 1, 5), None);
    }

    // With no particle there is none to hold.
    #[test]
    fn no_particles() {
        assert_eq!(chosen(0, 0, 0), Some(-1));
    }

    // 1E4320 to 1E43A0
    #[test]
    fn the_partner_of_each_break_type() {
        assert_eq!([partner(0, 0, 2, 8), partner(0, 1, 2, 8)], [Some(3), Some(1)]);
        assert_eq!([partner(1, 0, 2, 8), partner(1, 0, 6, 8)], [Some(7), Some(0)]);
        assert_eq!([partner(2, 0, 2, 8), partner(3, 0, 2, 8), partner(9, 0, 2, 8)], [Some(0), Some(7), None]);
    }

    #[test]
    fn a_new_memory_holds_nothing() {
        let held = Held::default();
        assert!(!held.broken && held.whole == -1.0 && held.particle == -1);
    }
}
