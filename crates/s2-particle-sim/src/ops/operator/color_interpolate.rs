// Moves a colour from the one a particle was born with towards another over a part of its life.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_ColorInterpolate", list: List::Operators, engine: &[0x1DBCF0, 0x1DBD50], notes: &[], build };

struct ColorInterpolate {
    color: Vec3,
    time: [f32; 2],
    field: Attribute,
    ease: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    // `1DBCF0`
    let color = b.color("m_ColorFade")?.rgb.map(|c| f32::from(c) / 255.0);
    let time = [b.float("m_flFadeStartTime")?, b.float("m_flFadeEndTime")?];
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(ColorInterpolate { color, time, field, ease: b.bool("m_bEaseInOut")? }))
}

impl ColorInterpolate {
    /// How much of the other colour a particle has at `age`; `None` leaves it alone.
    fn part(&self, age: f32, life: f32) -> Option<f32> {
        let [start, end] = self.time;
        (0.0 < life).then(|| {
            let x = math::saturate((age / life - start) * (1.0 / (end - start)));
            if self.ease {
                (x * -2.0 + 3.0) * (x * x)
            } else {
                x
            }
        })
    }

    fn mixed(&self, now: Vec3, initial: Vec3, part: Option<f32>, strength: f32) -> Vec3 {
        let v = part.map_or(now, |p| std::array::from_fn(|k| (self.color[k] - initial[k]) * p + initial[k]));
        if strength < 1.0 {
            // A weaker operator pulls back to the initial colour, not to what is there.
            std::array::from_fn(|k| v[k] * strength + initial[k] * (1.0 - strength))
        } else {
            v
        }
    }
}

impl Operator for ColorInterpolate {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::LIFETIME.set() | Attribute::CREATION_TIME.set(), writes: self.field.set(), initial: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        if self.time[0] == self.time[1] {
            return;
        }
        for i in 0..cx.particles.lanes() {
            let part = self.part(cx.age(i), cx.particles.float(Attribute::LIFETIME, i));
            let v = self.mixed(cx.particles.vector(self.field, i), cx.particles.initial_vector(self.field, i), part, strength);
            cx.particles.set_vector(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(time: [f32; 2], ease: bool) -> ColorInterpolate {
        ColorInterpolate { color: [1.0, 0.5, 0.0], time, field: Attribute::TINT, ease }
    }

    // 1DC015, 1DC5C4
    #[test]
    fn linear_and_eased_over_a_part_of_life() {
        let line = op([0.25, 0.75], false);
        assert_eq!([line.part(0.0, 2.0), line.part(0.75, 2.0), line.part(1.0, 2.0), line.part(3.0, 2.0)], [Some(0.0), Some(0.25), Some(0.5), Some(1.0)]);
        assert_eq!(op([0.25, 0.75], true).part(0.75, 2.0), Some(0.15625));
    }

    // 1DC19F
    #[test]
    fn from_the_initial_colour() {
        let f = op([0.0, 1.0], false);
        assert_eq!(f.mixed([9.0; 3], [0.0, 1.0, 0.5], Some(0.5), 1.0), [0.5, 0.75, 0.25]);
        assert_eq!(f.mixed([9.0; 3], [0.0, 1.0, 0.5], Some(0.0), 1.0), [0.0, 1.0, 0.5]);
    }

    // 1DC08E
    #[test]
    fn strength_mixes_with_the_initial_colour() {
        let f = op([0.0, 1.0], false);
        assert_eq!(f.mixed([9.0; 3], [0.0, 1.0, 0.5], Some(0.5), 0.5), [0.25, 0.875, 0.375]);
        // Also for one that is left alone.
        assert_eq!(f.mixed([1.0; 3], [0.0; 3], None, 0.25), [0.25; 3]);
    }

    #[test]
    fn no_life_leaves_the_colour() {
        let f = op([0.0, 1.0], false);
        assert_eq!([f.part(1.0, 0.0), f.part(1.0, -1.0)], [None, None]);
        assert_eq!(f.mixed([9.0; 3], [0.0; 3], None, 1.0), [9.0; 3]);
    }

    // A range that runs backwards counts down.
    #[test]
    fn a_reversed_range() {
        let f = op([0.75, 0.25], false);
        assert_eq!([f.part(0.0, 1.0), f.part(0.5, 1.0), f.part(1.0, 1.0)], [Some(1.0), Some(0.5), Some(0.0)]);
    }
}
