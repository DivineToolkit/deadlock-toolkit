// Moves a colour from the one a particle was born with towards one of its own, over a part of its life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_ColorInterpolateRandom", list: List::Operators, engine: &[0x1DC830, 0x1DC780], notes: &[], build };

struct Fade {
    least: Vec3,
    most: Vec3,
    time: [f32; 2],
    field: Attribute,
    ease: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let least = b.color("m_ColorFadeMin")?.rgb.map(|c| f32::from(c) / 255.0);
    let most = b.color("m_ColorFadeMax")?.rgb.map(|c| f32::from(c) / 255.0);
    let time = [b.float("m_flFadeStartTime")?, b.float("m_flFadeEndTime")?];
    let field = b.attribute_or("m_nFieldOutput", Attribute::TINT)?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let ease = b.bool("m_bEaseInOut")?;
    Ok(Built::operator(Fade { least, most, time, field, ease }))
}

impl Fade {
    /// How much of its colour a particle has at `age`.
    fn part(&self, age: f32, life: f32) -> f32 {
        let [start, end] = self.time;
        // A broken number stays one.
        let x = ((age / life - start) * (1.0 / (end - start))).clamp(0.0, 1.0);
        if self.ease {
            (x * x) * (x * -2.0 + 3.0)
        } else {
            x
        }
    }

    /// The particle's own colour. Eased, each channel has its own number; else one serves all three.
    fn color(&self, mut draw: impl FnMut(i32) -> f32) -> Vec3 {
        let draws = if self.ease { [draw(3), draw(7), draw(9)] } else { [draw(3); 3] };
        std::array::from_fn(|k| (self.most[k] - self.least[k]) * draws[k] + self.least[k])
    }
}

impl Operator for Fade {
    type State = ();

    fn access(&self) -> Access {
        let reads = Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set() | Attribute::ID.set();
        Access { reads, writes: self.field.set(), initial: self.field.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        if self.time[0] == self.time[1] {
            return;
        }
        let first = cx.random.salt().wrapping_add(cx.random.seed());
        for i in 0..cx.particles.lanes() {
            let life = cx.particles.float(Attribute::LIFETIME, i);
            if 0.0 < life {
                let id = cx.particles.int(Attribute::ID, i);
                let color = self.color(|k| cx.random.at(first.wrapping_add(k).wrapping_add(id)));
                let from = cx.particles.initial_vector(self.field, i);
                let t = self.part(cx.age(i), life);
                cx.particles.set_vector(self.field, i, math::add(math::scale(math::sub(color, from), t), from));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fade(ease: bool) -> Fade {
        Fade { least: [0.0, 0.25, 1.0], most: [1.0, 0.75, 0.0], time: [0.25, 0.75], field: Attribute::TINT, ease }
    }

    // 1DC830, both ways
    #[test]
    fn linear_and_eased_over_a_part_of_life() {
        let at = |ease, age| fade(ease).part(age, 2.0);
        assert_eq!([at(false, 0.0), at(false, 0.75), at(false, 3.0)], [0.0, 0.25, 1.0]);
        assert_eq!(at(true, 0.75), 0.15625);
    }

    #[test]
    fn one_number_for_all_channels_without_ease() {
        let draw = |k: i32| k as f32 * 0.1;
        let c = fade(false).color(draw);
        assert!((c[0] - 0.3).abs() < 1e-6 && (c[1] - 0.4).abs() < 1e-6 && (c[2] - 0.7).abs() < 1e-6);
    }

    #[test]
    fn a_number_for_each_channel_with_ease() {
        let c = fade(true).color(|k| {
            if k == 3 {
                0.0
            } else if k == 7 {
                0.5
            } else {
                1.0
            }
        });
        assert_eq!(c, [0.0, 0.5, 0.0]);
    }
}
