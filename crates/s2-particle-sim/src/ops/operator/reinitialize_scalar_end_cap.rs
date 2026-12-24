// Draws a new number for every particle, once, when the endcap starts.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_ReinitializeScalarEndCap", list: List::Operators, engine: &[0x1CE500], notes: &[], build };

struct Reinitialize {
    field: Attribute,
    min: f32,
    max: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let [mut min, mut max] = [b.float("m_flOutputMin")?, b.float("m_flOutputMax")?];
    if matches!(field, Attribute::ALPHA | Attribute::ALPHA2) {
        [min, max] = [min, max].map(math::saturate);
    }
    Ok(Built::operator(Reinitialize { field, min, max }))
}

impl Reinitialize {
    fn value(&self, random: f32, old: f32, strength: f32) -> f32 {
        (((self.max - self.min) * random + self.min) - old) * strength + old
    }
}

impl Operator for Reinitialize {
    /// Whether it has drawn.
    type State = bool;

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, done: &mut bool, cx: &mut StepCx, strength: f32) {
        if !cx.time.in_endcap || std::mem::replace(done, true) {
            return;
        }
        for i in 0..cx.particles.len() {
            let value = self.value(cx.random.query(), cx.particles.float(self.field, i), strength);
            cx.particles.set_float(self.field, i, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1CE5F7 to 1CE610
    #[test]
    fn part_of_the_way_to_the_drawn_number() {
        let r = Reinitialize { field: Attribute::RADIUS, min: 2.0, max: 6.0 };
        assert_eq!(r.value(0.5, 0.0, 1.0), 4.0);
        assert_eq!(r.value(0.5, 0.0, 0.25), 1.0);
        assert_eq!(r.value(0.0, 10.0, 0.5), 6.0);
    }
}
