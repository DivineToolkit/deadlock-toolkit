// Gives each new particle a colour between two, mixed with the light of the scene.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_RandomColor", list: List::Initializers, engine: &[0x144F50, 0x145160, 0x144AF0, 0x144BB0, 0x144830], notes: &[], build };

struct RandomColor {
    min: Vec3,
    max: Vec3,
    field: Attribute,
    tint: Option<Tint>,
}

/// Mixes the scene's light in, kept between two colours and made stronger.
struct Tint {
    min: [u8; 3],
    max: [u8; 3],
    part: f32,
    strength: f32,
    blend: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let [min, max] = [b.color("m_ColorMin")?, b.color("m_ColorMax")?].map(|c| c.rgb.map(|v| f32::from(v) / 255.0));
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let part = b.float("m_flTintPerc")?;
    let [least, most] = [b.color("m_TintMin")?, b.color("m_TintMax")?].map(|c| c.rgb);
    let tint = Tint { min: least, max: most, part, strength: b.float("m_flLightAmplification")?, blend: b.choice("m_nTintBlendMode")? };
    if part != 0.0 && !(0..=4).contains(&tint.blend) {
        return Err(BuildError(Reason::Field { field: format!("m_nTintBlendMode = {}", tint.blend) }));
    }
    // The light is the same everywhere here: neither the point nor how far it has to move for a new look at it counts.
    b.ignore(&["m_nTintCP", "m_flUpdateThreshold"]);
    Ok(Built::initializer(RandomColor { min, max, field, tint: (part != 0.0).then_some(tint) }))
}

impl RandomColor {
    fn pick(&self, t: f32, light: Option<Vec3>) -> Vec3 {
        std::array::from_fn(|k| {
            let v = (self.max[k] - self.min[k]) * t + self.min[k];
            match (&self.tint, light) {
                (Some(tint), Some(light)) => tint.mix(v, light[k]),
                _ => v,
            }
        })
    }

    fn light(&self, light: [u8; 3]) -> Option<Vec3> {
        self.tint.as_ref().map(|t| t.light(light))
    }
}

impl Tint {
    // `144BB0`
    fn light(&self, light: [u8; 3]) -> Vec3 {
        let strength = self.strength / 255.0;
        std::array::from_fn(|k| f32::from(light[k].min(self.max[k]).max(self.min[k])) * strength)
    }

    // `144830`
    fn mix(&self, v: f32, light: f32) -> f32 {
        let mixed = match self.blend {
            0 => light,
            1 if light >= 0.5 => 1.0 - ((1.0 - v) + (1.0 - v)) * (1.0 - light),
            1 => (v + v) * light,
            2 => v.min(light),
            3 => v.max(light),
            _ => v * light,
        };
        ((mixed - v) * self.part + v).min(1.0)
    }
}

impl Initializer for RandomColor {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let light = self.light(cx.light);
        for i in new {
            // One draw for all three channels.
            let t = cx.random.query();
            cx.particles.set_vector(self.field, i, self.pick(t, light));
        }
    }

    // `145160`
    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        let light = self.light(cx.light);
        for group in groups {
            for (lane, t) in cx.random.four().into_iter().enumerate() {
                cx.particles.set_vector(self.field, group * 4 + lane, self.pick(t, light));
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
        let c = RandomColor { min: [1.0, 0.0, 0.5], max: [0.0, 1.0, 0.5], field: Attribute::TINT, tint: None };
        assert_eq!(c.pick(0.25, None), [0.75, 0.25, 0.5]);
        assert_eq!(c.pick(0.0, None), c.min);
    }

    #[test]
    fn the_light_is_kept_between_two_colours() {
        let t = Tint { min: [10, 0, 0], max: [255, 100, 255], part: 1.0, strength: 2.0, blend: 0 };
        assert_eq!(t.light([0, 200, 51]), [10.0, 100.0, 51.0].map(|v| v * (2.0 / 255.0)));
    }

    #[test]
    fn a_tint_mixes_by_its_mode_and_stays_below_one() {
        let mixed = |blend, light| Tint { min: [0; 3], max: [255; 3], part: 0.5, strength: 1.0, blend }.mix(0.25, light);
        assert_eq!([0, 1, 2, 3, 4].map(|b| mixed(b, 0.75)), [0.5, 0.4375, 0.25, 0.5, 0.21875]);
        assert_eq!([mixed(1, 0.25), mixed(2, 0.0), mixed(0, 3.0)], [0.1875, 0.125, 1.0]);
    }
}
