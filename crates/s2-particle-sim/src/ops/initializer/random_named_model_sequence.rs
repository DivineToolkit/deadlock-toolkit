// Gives new particles the number of one of the named sequences of a model.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_RandomNamedModelSequence", list: List::Initializers, engine: &[0x1653E0, 0x165630, 0xA0970, 0x14D640], notes: &[], build };

/// The engine's memory for this function holds so many numbers.
const MOST: usize = 64;

struct NamedSequence {
    model: Option<String>,
    names: Vec<String>,
    shuffle: bool,
    linear: bool,
    field: Attribute,
}

#[derive(Clone, Default)]
struct Walk {
    cursor: usize,
    /// Positions in the names.
    order: Vec<usize>,
    /// By name, looked up at the first particle.
    numbers: Option<Vec<i32>>,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let own = b.resource("m_hModel")?;
    let drawn = if b.bool_or("m_bModelFromRenderer", false)? { b.definition().drawn_model.clone() } else { None };
    let mut names = b.texts("m_names")?;
    names.truncate(MOST);
    let field = b.attribute_or("m_nFieldOutput", Attribute::SEQUENCE)?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let model = drawn.unwrap_or(own);
    Ok(Built::initializer(NamedSequence { model, names, shuffle: b.bool_or("m_bShuffle", false)?, linear: b.bool_or("m_bLinear", false)?, field }))
}

/// One draw for each position but the first, from the last down.
fn mix(order: &mut [usize], random: &mut Random) {
    for k in (1..order.len()).rev() {
        let other = truncate((k + 1) as f32 * random.query()).max(0) as usize;
        order.swap(k, other.min(k));
    }
}

impl NamedSequence {
    fn numbers(&self, cx: &StepCx) -> Vec<i32> {
        let all = self.model.as_deref().and_then(|m| cx.sequences(m)).unwrap_or_default();
        let number = |name: &String| all.iter().position(|s| s.eq_ignore_ascii_case(name)).map_or(-1, |k| k as i32);
        self.names.iter().map(number).collect()
    }

    fn next(&self, walk: &mut Walk, random: &mut Random) -> usize {
        if !(self.shuffle || self.linear) {
            return if self.names.len() > 1 { truncate(self.names.len() as f32 * random.query()).max(0) as usize } else { 0 };
        }
        if walk.cursor >= walk.order.len() {
            if self.shuffle {
                mix(&mut walk.order, random);
            }
            walk.cursor = 0;
        }
        walk.cursor += 1;
        walk.order.get(walk.cursor - 1).copied().unwrap_or(0)
    }
}

impl Initializer for NamedSequence {
    type State = Walk;

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    // `1653E0`
    fn create(&self, random: &mut Random) -> Walk {
        let mut order: Vec<usize> = (0..self.names.len()).collect();
        if self.shuffle {
            mix(&mut order, random);
        }
        Walk { order, ..Walk::default() }
    }

    /// It goes on where it was.
    fn restart(&self, _: &mut Walk, _: &mut StepCx) {}

    fn run(&self, walk: &mut Walk, cx: &mut StepCx, new: Range<usize>) {
        let numbers = walk.numbers.take().unwrap_or_else(|| self.numbers(cx));
        for i in new {
            let k = self.next(walk, &mut cx.random);
            // Without any name the engine's memory still holds 0.
            cx.particles.set_float(self.field, i, numbers.get(k).copied().unwrap_or(0) as f32);
        }
        walk.numbers = Some(numbers);
    }
}
