// Shows the digits of a control point's position, one a particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_SequenceFromCP", list: List::Initializers, engine: &[0x146700, 0x1465D0, 0x146620], notes: &[], build };

struct Digits {
    declares_kill: bool,
    radius_scale: bool,
    point: usize,
    offset: Vec3,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let declares_kill = b.bool("m_bKillUnused")?;
    let radius_scale = b.bool("m_bRadiusScale")?;
    let point = usize::try_from(b.int("m_nCP")?).unwrap_or(usize::MAX);
    let offset = b.vector("m_vecOffset")?;
    Ok(Built::initializer(Digits { declares_kill, radius_scale, point, offset }))
}

/// How many digits a number has; one below 1 has none.
fn digits(v: f32) -> i32 {
    truncate((v * 10.0).log10()).max(0)
}

/// Takes the last digit off the last number that has one. Those of the second number count from 10, of the third from 20.
fn next_digit(numbers: &mut Vec3) -> Option<f32> {
    let (k, number) = numbers.iter_mut().enumerate().rev().find(|(_, v)| **v >= 1.0)?;
    let digit = *number % 10.0;
    *number = (*number / 10.0).floor().max(0.0);
    Some(digit + (10 * k) as f32)
}

impl Digits {
    fn moves(&self) -> bool {
        self.offset != [0.0; 3]
    }
}

impl Initializer for Digits {
    type State = ();

    fn access(&self) -> Access {
        let mut writes = Attribute::SEQUENCE.set();
        let mut reads = AttributeSet::default();
        if self.moves() {
            writes |= Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
            reads = Attribute::PREVIOUS_POSITION.set() | Attribute::RADIUS.set();
        }
        if self.declares_kill {
            writes |= Attribute::LIFETIME.set();
        }
        Access { writes, reads, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let mut numbers = cx.points.get(self.point).position;
        let shown = numbers.iter().fold(0i32, |sum, v| sum.saturating_add(digits(*v))).min(new.len() as i32);
        let mut shift = self.offset.map(|o| ((shown - 1) as f32 * o) * 0.5);
        for i in new {
            let Some(sequence) = next_digit(&mut numbers) else {
                // With or without the kill field.
                cx.particles.set_float(Attribute::LIFETIME, i, -1.0);
                continue;
            };
            cx.particles.set_float(Attribute::SEQUENCE, i, sequence);
            if !self.moves() {
                continue;
            }
            let size = if self.radius_scale { cx.particles.float(Attribute::RADIUS, i) } else { 1.0 };
            for field in [Attribute::POSITION, Attribute::PREVIOUS_POSITION] {
                let at = cx.particles.vector(field, i);
                cx.particles.set_vector(field, i, math::add(math::scale(shift, size), at));
            }
            shift = math::sub(shift, self.offset);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 146700
    #[test]
    fn the_last_digit_comes_first() {
        let mut numbers = [7.0, 0.0, 305.0];
        let shown: Vec<_> = std::iter::from_fn(|| next_digit(&mut numbers)).collect();
        assert_eq!(shown, [25.0, 20.0, 23.0, 7.0]);
    }

    #[test]
    fn counts_the_digits() {
        assert_eq!([0.0, 0.5, 1.0, 9.0, 10.0, 305.0, -4.0].map(digits), [0, 0, 1, 1, 2, 3, 0]);
    }
}
