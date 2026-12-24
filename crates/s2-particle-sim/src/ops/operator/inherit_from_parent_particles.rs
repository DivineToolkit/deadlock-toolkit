// Gives every particle, each frame, a value of a particle of the parent system.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_InheritFromParentParticles", list: List::Operators, engine: &[0x1F_6C30], notes: &[], build };

struct Inherit {
    scale: f32,
    field: Attribute,
    increment: i32,
    random: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Inherit {
        scale: b.float("m_flScale")?,
        field: b.attribute("m_nFieldOutput")?,
        increment: b.int("m_nIncrement")?,
        random: b.bool("m_bRandomDistribution")?,
    }))
}

/// The parent's particle to take next; it goes on where the frame before left it.
#[derive(Clone, Default)]
struct Cursor {
    at: i32,
}

/// Blocks of four are found by dividing towards 0; before the first there is nothing to take.
fn place(i: i32) -> Option<usize> {
    usize::try_from(i / 4 * 4 + (i & 3)).ok()
}

impl Inherit {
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

    fn nothing(&self) -> Cell {
        match self.field.kind() {
            AttributeKind::Vector => Cell::Vector([0.0; 3]),
            AttributeKind::Int => Cell::Int(0),
            _ => Cell::Float(0.0),
        }
    }
}

impl Operator for Inherit {
    type State = Cursor;

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    // The class has no slot 21.
    fn restart(&self, _: &mut Cursor, _: &mut StepCx) {}

    // The strength is not asked.
    fn run(&self, state: &mut Cursor, cx: &mut StepCx, _strength: f32) {
        let Some(count) = cx.parent().map(|p| p.particles().len()).filter(|n| *n > 0) else { return };
        let last = i32::try_from(count - 1).unwrap_or(i32::MAX);
        let own: Range<usize> = 0..cx.particles.len();
        for i in own {
            if self.random {
                state.at = math::truncate(last.wrapping_add(1) as f32 * cx.random.query());
            } else if state.at > last {
                state.at = 0;
            }
            let Some(parent) = cx.parent() else { return };
            let value = place(state.at).map_or_else(|| self.nothing(), |k| parent.particles().get(self.field, k));
            cx.particles.set(self.field, i, self.taken(value));
            state.at = state.at.wrapping_add(self.increment);
        }
    }
}
