// Gives each new particle a colour between two.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_RandomColor", list: List::Initializers, engine: &[0x144F50, 0x145160, 0x144AF0], notes: &[], build };

struct RandomColor {
    min: Vec3,
    max: Vec3,
    field: Attribute,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let [min, max] = [b.color("m_ColorMin")?, b.color("m_ColorMax")?].map(|c| c.rgb.map(|v| f32::from(v) / 255.0));
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    // The tint mixes in the light at a control point; without it these fields do nothing.
    let tint = b.float("m_flTintPerc")?;
    b.expect("m_flTintPerc", tint == 0.0);
    b.ignore(&["m_TintMin", "m_TintMax", "m_flUpdateThreshold", "m_nTintCP", "m_nTintBlendMode", "m_flLightAmplification"]);
    Ok(Built::initializer(RandomColor { min, max, field }))
}

impl RandomColor {
    fn pick(&self, t: f32) -> Vec3 {
        std::array::from_fn(|k| (self.max[k] - self.min[k]) * t + self.min[k])
    }
}

impl Initializer for RandomColor {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        for i in new {
            // One draw for all three channels.
            let t = cx.random.query();
            cx.particles.set_vector(self.field, i, self.pick(t));
        }
    }

    // `145160`
    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        for group in groups {
            for (lane, t) in cx.random.four().into_iter().enumerate() {
                cx.particles.set_vector(self.field, group * 4 + lane, self.pick(t));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 144FA0
    #[test]
    fn channels_move_together_and_may_run_backwards() {
        let c = RandomColor { min: [1.0, 0.0, 0.5], max: [0.0, 1.0, 0.5], field: Attribute::TINT };
        assert_eq!(c.pick(0.25), [0.75, 0.25, 0.5]);
        assert_eq!(c.pick(0.0), c.min);
    }
}
