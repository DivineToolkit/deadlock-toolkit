// Gives each new particle a sequence number of its sheet.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_RandomSequence", list: List::Initializers, engine: &[0x1461A0, 0x146060, 0x145DD0], notes: &[], build };

/// The engine's memory for this function holds a cursor and this many numbers.
const TABLE: i32 = 64;

struct RandomSequence {
    min: i32,
    max: i32,
    shuffle: bool,
    linear: bool,
    /// Sequence and weight.
    list: Vec<(i32, f32)>,
    /// The sum of the weights above 0.
    total: f32,
}

#[derive(Clone, Default)]
struct Walk {
    ready: bool,
    cursor: i32,
    order: Vec<i32>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let (mut min, mut max) = (b.int_or("m_nSequenceMin", 0)?, b.int_or("m_nSequenceMax", 0)?);
    let shuffle = b.bool_or("m_bShuffle", false)?;
    let linear = b.bool_or("m_bLinear", false)?;
    let list = b.objects("m_WeightedList", |b| Ok((b.int_or("m_nSequence", 0)?, b.float_or("m_flRelativeWeight", 1.0)?)))?;
    let total = list.iter().filter(|(_, w)| *w > 0.0).fold(0.0, |sum, (_, w)| w + sum);
    // A list replaces the range (`145DD0`).
    if !list.is_empty() {
        min = list.iter().fold(i32::MAX, |m, (s, _)| m.min(*s));
        max = list.iter().fold(0, |m, (s, _)| m.max(*s));
    }
    if (shuffle || linear) && (min < 0 || max >= TABLE || min >= TABLE) {
        return Err(BuildError(Reason::Field { field: format!("m_nSequenceMax = {max}") }));
    }
    // The game shuffles when it makes the system, which moves the draws of everything after; here it waits for the first
    // particle.
    b.expect("m_bShuffle", !shuffle);
    Ok(Built::initializer(RandomSequence { min, max, shuffle, linear, list, total }))
}

impl RandomSequence {
    /// The function's memory as the engine starts it (`146060`).
    fn start(&self, cx: &mut StepCx) -> Walk {
        let mut walk = Walk { ready: true, cursor: 0, order: Vec::new() };
        if self.shuffle || self.linear {
            walk.cursor = self.min;
            walk.order = (0..TABLE).map(|n| if (self.min..=self.max).contains(&n) { n } else { 0 }).collect();
            if self.shuffle {
                self.mix(&mut walk.order, cx);
            }
        }
        walk
    }

    /// One draw for each number but the lowest, from the top down.
    fn mix(&self, order: &mut [i32], cx: &mut StepCx) {
        let mut top = self.max;
        while top > self.min {
            let other = self.min + truncate((top - self.min + 1) as f32 * cx.random.query());
            let other = other.clamp(self.min, top);
            order.swap(top as usize, other as usize);
            top -= 1;
        }
    }

    fn next(&self, walk: &mut Walk, cx: &mut StepCx) -> f32 {
        if !self.list.is_empty() {
            return self.weighted(walk, cx);
        }
        if !(self.shuffle || self.linear) {
            let count = self.max.wrapping_sub(self.min).wrapping_add(1) as f32;
            return self.min.wrapping_add(truncate(count * cx.random.query())) as f32;
        }
        if walk.cursor > self.max {
            if self.shuffle {
                self.mix(&mut walk.order, cx);
            }
            walk.cursor = self.min;
        }
        let v = walk.order.get(walk.cursor as usize).copied().unwrap_or(0);
        walk.cursor += 1;
        v as f32
    }

    fn weighted(&self, walk: &mut Walk, cx: &mut StepCx) -> f32 {
        let mut picked = 0.0;
        if self.total > 0.0 {
            // In order the cursor itself is the place in the weights, and it starts at the lowest sequence.
            let mut left = if self.linear { walk.cursor as f32 } else { self.total * cx.random.query() };
            for &(sequence, weight) in &self.list {
                if weight > 0.0 {
                    left -= weight;
                    picked = sequence as f32;
                    if left < 0.0 {
                        break;
                    }
                }
            }
        }
        if self.linear {
            walk.cursor = walk.cursor.wrapping_add(1);
            if walk.cursor as f32 >= self.total.ceil() {
                walk.cursor = 0;
            }
        }
        picked
    }
}

impl Initializer for RandomSequence {
    type State = Walk;

    fn access(&self) -> Access {
        Access { writes: Attribute::SEQUENCE.set(), ..Access::default() }
    }

    // No own form for groups.
    fn run(&self, walk: &mut Walk, cx: &mut StepCx, new: Range<usize>) {
        if !walk.ready {
            *walk = self.start(cx);
        }
        for i in new {
            let v = self.next(walk, cx);
            cx.particles.set_float(Attribute::SEQUENCE, i, v);
        }
    }
}
