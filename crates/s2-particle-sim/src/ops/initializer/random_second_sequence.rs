// Gives each new particle a second sequence number of its sheet.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_RandomSecondSequence", list: List::Initializers, engine: &[0x151ED0], notes: &[], build };

struct SecondSequence {
    min: i32,
    max: i32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let min = b.int("m_nSequenceMin")?;
    let max = b.int("m_nSequenceMax")?;
    Ok(Built::initializer(SecondSequence { min, max }))
}

impl SecondSequence {
    /// The number for a draw from 0 to 1.
    fn pick(&self, draw: f32) -> f32 {
        let count = self.max.wrapping_sub(self.min).wrapping_add(1) as f32;
        self.min.wrapping_add(truncate(count * draw)) as f32
    }
}

impl Initializer for SecondSequence {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: Attribute::SEQUENCE1.set(), ..Access::default() }
    }

    // No own form for groups.
    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        for i in new {
            let v = self.pick(cx.random.query());
            cx.particles.set_float(Attribute::SEQUENCE1, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 151F20 to 151F7D
    #[test]
    fn each_number_of_the_range_has_an_equal_share() {
        let s = SecondSequence { min: 2, max: 5 };
        assert_eq!([0.0, 0.24, 0.25, 0.75, 0.999].map(|r| s.pick(r)), [2.0, 2.0, 3.0, 5.0, 5.0]);
    }

    #[test]
    fn one_number_is_always_picked() {
        let s = SecondSequence { min: 7, max: 7 };
        assert_eq!([s.pick(0.0), s.pick(0.999)], [7.0, 7.0]);
    }

    // A range the wrong way round counts down from its lower field.
    #[test]
    fn a_reversed_range_counts_down() {
        assert_eq!(SecondSequence { min: 4, max: 0 }.pick(0.9), 2.0);
    }
}
