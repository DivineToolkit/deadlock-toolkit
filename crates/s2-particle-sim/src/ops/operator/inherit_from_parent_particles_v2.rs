// Keeps a value of each particle like that of the parent particle it belongs to.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_InheritFromParentParticlesV2", list: List::Operators, engine: &[0x1F74F0, 0x1F70E0, 0x1F6F70], notes: &[], build };

/// What happens to a particle whose parent particle is gone.
const KILL: i64 = 0;
const FIND_NEW: i64 = 1;
const SAME_INDEX: i64 = 2;

struct Inherit {
    scale: FloatValue,
    field: Attribute,
    increment: FloatValue,
    sub_sample: bool,
    random: bool,
    reverse: bool,
    missing: i64,
    interpolation: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let scale = b.float_input("m_flScale")?;
    let field = b.attribute("m_nFieldOutput")?;
    let increment = b.float_input("m_nIncrement")?;
    let sub_sample = b.bool("m_bSubSample")?;
    let random = b.bool("m_bRandomDistribution")?;
    let reverse = b.bool("m_bReverse")?;
    let missing = b.choice("m_nMissingParentBehavior")?;
    let interpolation = b.float_input("m_flInterpolation")?;
    Ok(Built::operator(Inherit { scale, field, increment, sub_sample, random, reverse, missing, interpolation }))
}

/// Blocks of four are found by dividing towards 0, as the engine does.
fn place(i: i32) -> Option<usize> {
    usize::try_from(i / 4 * 4 + (i & 3)).ok()
}

impl Inherit {
    /// Moves the particle's value towards the parent's, or between two of the parent's by `between`.
    fn take(&self, cx: &mut StepCx, i: usize, from: i32, scale: f32, toward: f32, between: f32) {
        let Some(parent) = cx.parent() else { return };
        let p = parent.particles();
        let of = |k: i32| place(k).map(|k| p.get(self.field, k));
        let Some(source) = of(from) else { return };
        let next = if between <= 0.0 {
            from
        } else if self.reverse {
            (from - 1).max(0)
        } else {
            (from + 1).min(i32::try_from(p.len()).unwrap_or(i32::MAX) - 1)
        };
        let other = of(next).unwrap_or(source);
        let unit = math::saturate;
        let current = cx.particles.get(self.field, i);
        let value = match (source, other, current) {
            (Cell::Vector(a), Cell::Vector(b), Cell::Vector(current)) => {
                let color = self.field == Attribute::TINT || self.field == Attribute::GLOW;
                let scaled = |v: Vec3| {
                    let v = math::scale(v, scale);
                    if color {
                        v.map(unit)
                    } else {
                        v
                    }
                };
                let mut v = scaled(a);
                if between > 0.0 {
                    let w = scaled(b);
                    v = std::array::from_fn(|k| (w[k] - v[k]) * between + v[k]);
                }
                Cell::Vector(std::array::from_fn(|k| (v[k] - current[k]) * toward + current[k]))
            }
            (Cell::Float(a), Cell::Float(b), Cell::Float(current)) => {
                let mut v = scale * a;
                if between > 0.0 {
                    v += unit(between) * (scale * b - v);
                }
                let v = unit(toward) * (v - current) + current;
                let opacity = self.field == Attribute::ALPHA || self.field == Attribute::ALPHA2;
                Cell::Float(if opacity { unit(v) } else { v })
            }
            _ => source,
        };
        cx.particles.set(self.field, i, value);
    }
}

impl Operator for Inherit {
    type State = ();

    fn access(&self) -> Access {
        let kept = Attribute::PARENT_INDEX.set() | Attribute::PARENT_ID.set();
        Access { reads: self.field.set() | kept, writes: self.field.set() | kept, parent_ids: !self.random, ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let Some(count) = cx.parent().map(|p| p.particles().len()) else { return };
        if count == 0 {
            if self.missing == KILL {
                (0..cx.particles.len()).for_each(|i| cx.kill(i));
            }
            return;
        }
        let last = i32::try_from(count - 1).unwrap_or(i32::MAX);
        let scale = self.scale.reader(cx);
        let increment = self.increment.reader(cx);
        let interpolation = self.interpolation.reader(cx);
        let start = if self.reverse { last } else { 0 };
        let mut at = start;
        let mut part = 0.0_f32;
        // The engine moves on in the scales and interpolations only for a particle that takes a value.
        let mut taken = 0;
        for i in 0..cx.particles.len() {
            if self.random {
                at = math::truncate(last.wrapping_add(1) as f32 * cx.random.query());
            } else if at > last || at < 0 {
                at = start;
            }
            let step = increment.at(cx, i);
            let sub_sample = self.sub_sample && step < 1.0;
            let id_of = |cx: &StepCx, k: i32| cx.parent().and_then(|p| place(k).map(|k| p.particles().int(Attribute::ID, k))).unwrap_or(0);
            if cx.particles.int(Attribute::PARENT_ID, i) < 0 && cx.particles.int(Attribute::PARENT_INDEX, i) < 0 {
                let id = id_of(cx, at);
                cx.particles.set(Attribute::PARENT_ID, i, Cell::Int(id));
                cx.particles.set(Attribute::PARENT_INDEX, i, Cell::Int(at));
            }
            let mut inherits = cx.particles.int(Attribute::PARENT_ID, i) != PARENT_GONE;
            if !inherits {
                let found = match self.missing {
                    KILL => {
                        cx.kill(i);
                        None
                    }
                    FIND_NEW => Some(math::truncate(count as f32 * cx.random.query())),
                    SAME_INDEX => Some(cx.particles.int(Attribute::PARENT_INDEX, i).min(last).max(0)),
                    _ => None,
                };
                if let Some(k) = found {
                    let id = id_of(cx, k);
                    cx.particles.set(Attribute::PARENT_ID, i, Cell::Int(id));
                    cx.particles.set(Attribute::PARENT_INDEX, i, Cell::Int(k));
                    inherits = true;
                }
            }
            if inherits {
                let toward = interpolation.at(cx, taken);
                let factor = scale.at(cx, taken);
                taken += 1;
                let from = cx.particles.int(Attribute::PARENT_INDEX, i);
                self.take(cx, i, from, factor, toward, part);
            }
            let way = if self.reverse { -1.0 } else { 1.0 };
            if !sub_sample {
                at = at.wrapping_add(math::truncate(way * step));
            } else {
                part += step;
                if part >= 1.0 {
                    part -= part.floor();
                    at = at.wrapping_add(math::truncate(way));
                }
            }
        }
    }
}
