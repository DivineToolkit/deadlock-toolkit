// Gives each new particle a value of a particle of the parent system.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_InheritFromParentParticles", list: List::Initializers, engine: &[0x1538F0], notes: &[], build };

struct Inherit {
    field: Attribute,
    scale: f32,
    increment: i32,
    random: bool,
    seed: i32,
    /// From behavior version 9 on the parent particle of each is kept.
    keep: bool,
}

/// Which of the parent's particles is next, and the draws made with a seed of its own.
#[derive(Debug, Clone, Default)]
struct Cursor {
    at: i32,
    draws: i32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let keep = b.definition().behavior_version >= 9;
    Ok(Built::initializer(Inherit {
        field: b.attribute("m_nFieldOutput")?,
        scale: b.float("m_flScale")?,
        increment: b.int("m_nIncrement")?,
        random: b.bool("m_bRandomDistribution")?,
        seed: b.int("m_nRandomSeed")?,
        keep,
    }))
}

/// Blocks of four are found by dividing towards 0, so below 0 the places come out turned round; `None` before the first.
fn place(i: i32) -> Option<usize> {
    usize::try_from(i / 4 * 4 + (i & 3)).ok()
}

/// What lies before the parent's first particle.
fn nothing(a: Attribute) -> Cell {
    match a.kind() {
        AttributeKind::Vector => Cell::Vector([0.0; 3]),
        AttributeKind::Int => Cell::Int(0),
        _ => Cell::Float(0.0),
    }
}

impl Inherit {
    /// The parent's value as the particle gets it: numbers scaled, opacities and colors kept between 0 and 1.
    fn taken(&self, value: Cell) -> Cell {
        let unit = math::saturate;
        match value {
            Cell::Float(v) => {
                let v = self.scale * v;
                let opacity = self.field == Attribute::ALPHA || self.field == Attribute::ALPHA2;
                Cell::Float(if opacity { unit(v) } else { v })
            }
            Cell::Vector(v) => {
                let v = math::scale(v, self.scale);
                let color = self.field == Attribute::TINT || self.field == Attribute::GLOW;
                Cell::Vector(if color { v.map(unit) } else { v })
            }
            Cell::Int(_) | Cell::Bones(_) => value,
        }
    }
}

impl Initializer for Inherit {
    type State = Cursor;

    fn access(&self) -> Access {
        Access { writes: self.field.set() | Attribute::PARENT_INDEX.set() | Attribute::PARENT_ID.set(), ..Access::default() }
    }

    // The class has no slot 21.
    fn restart(&self, _: &mut Cursor, _: &mut StepCx) {}

    fn run(&self, state: &mut Cursor, cx: &mut StepCx, new: Range<usize>) {
        let Some(count) = cx.parent().map(|p| p.particles().len()).filter(|n| *n > 0) else { return };
        let last = i32::try_from(count - 1).unwrap_or(i32::MAX);
        for i in new {
            if self.random {
                let draw = if self.seed == 0 {
                    cx.random.query()
                } else {
                    let index = cx.random.seed().wrapping_add(state.draws).wrapping_add(self.seed);
                    state.draws = state.draws.wrapping_add(1);
                    cx.random.at(index)
                };
                state.at = math::truncate(last.wrapping_add(1) as f32 * draw);
            } else if state.at > last {
                state.at = 0;
            }
            let Some(parent) = cx.parent() else { return };
            let from = place(state.at);
            let value = from.map_or_else(|| nothing(self.field), |k| parent.particles().get(self.field, k));
            let id = from.map_or(0, |k| parent.particles().int(Attribute::ID, k));
            cx.particles.set(self.field, i, self.taken(value));
            if self.keep {
                cx.particles.set(Attribute::PARENT_ID, i, Cell::Int(id));
                cx.particles.set(Attribute::PARENT_INDEX, i, Cell::Int(state.at));
            }
            state.at = state.at.wrapping_add(self.increment);
        }
    }
}
