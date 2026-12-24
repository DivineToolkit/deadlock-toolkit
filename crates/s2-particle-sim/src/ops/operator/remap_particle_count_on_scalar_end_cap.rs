// When the endcap begins, spreads a number over the particles by their place in the collection.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_RemapParticleCountOnScalarEndCap", list: List::Operators, engine: &[0x1CEA90, 0x1C9640, 0x1CEA30], notes: &[], build };

struct Spread {
    field: Attribute,
    input: [i64; 2],
    output: [f32; 2],
    /// Counts from the last particle.
    backwards: bool,
    method: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let input = [i64::from(b.int("m_nInputMin")?), i64::from(b.int("m_nInputMax")?)];
    let output = [b.float("m_flOutputMin")?, b.float("m_flOutputMax")?];
    let backwards = b.bool("m_bBackwards")?;
    Ok(Built::operator(Spread { field, input, output, backwards, method: b.choice("m_nSetMethod")? }))
}

impl Spread {
    /// The places written and the span they are mapped over, among `count` particles.
    fn places(&self, count: usize) -> (usize, usize, [f32; 2]) {
        let [mut low, mut high] = self.input;
        let count = i64::try_from(count).unwrap_or(i64::MAX);
        if self.backwards {
            (low, high) = (count - high - 1, count - low);
        }
        let (low, high) = (low.clamp(0, count), high.clamp(0, count));
        let span = [low as f32, (high - i64::from(self.backwards)) as f32];
        (low as usize, high as usize, span)
    }

    fn value(&self, place: usize, [first, last]: [f32; 2]) -> f32 {
        let mut ends = self.output;
        if self.backwards {
            ends.reverse();
        }
        if self.field == Attribute::ALPHA || self.field == Attribute::ALPHA2 {
            ends = ends.map(math::saturate);
        }
        let [from, to] = ends;
        let place = place as f32;
        if first == last {
            return if place - last < 0.0 { from } else { to };
        }
        math::saturate((place - first) / (last - first)) * (to - from) + from
    }

    fn result(&self, value: f32, current: f32, initial: f32, dt: f32) -> f32 {
        match self.method {
            1 => initial * value,
            2 => initial + value,
            3 => value * dt + current,
            4 => current * value,
            5 => current + value,
            _ => value,
        }
    }
}

impl Operator for Spread {
    /// Whether this endcap has had its turn.
    type State = bool;

    fn access(&self) -> Access {
        let initial = if matches!(self.method, 1 | 2) { self.field.set() } else { AttributeSet::EMPTY };
        Access { writes: self.field.set(), initial, keep_order: true, ..Access::default() }
    }

    fn run(&self, done: &mut bool, cx: &mut StepCx, strength: f32) {
        if !cx.time.in_endcap || std::mem::replace(done, true) {
            return;
        }
        let (first, end, span) = self.places(cx.particles.len());
        for i in first..end {
            let current = cx.particles.float(self.field, i);
            let initial = if matches!(self.method, 1 | 2) { cx.particles.initial_float(self.field, i) } else { 0.0 };
            let v = self.result(self.value(i, span), current, initial, cx.time.dt);
            cx.particles.set_float(self.field, i, (v - current) * strength + current);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(backwards: bool) -> Spread {
        Spread { field: Attribute::RADIUS, input: [0, 4], output: [2.0, 10.0], backwards, method: 0 }
    }

    // 1801CEB80
    #[test]
    fn places_are_mapped_in_order() {
        let a = op(false);
        assert_eq!(a.places(10), (0, 4, [0.0, 4.0]));
        assert_eq!([0, 1, 3].map(|i| a.value(i, [0.0, 4.0])), [2.0, 4.0, 8.0]);
    }

    #[test]
    fn backwards_counts_from_the_end() {
        let a = op(true);
        assert_eq!(a.places(10), (5, 10, [5.0, 9.0]));
        assert_eq!([a.value(5, [5.0, 9.0]), a.value(9, [5.0, 9.0])], [10.0, 2.0]);
    }

    #[test]
    fn places_past_the_count_are_left_out() {
        assert_eq!(op(false).places(2), (0, 2, [0.0, 2.0]));
    }

    // Slot 17: the places are those of birth, so no particle may change its own.
    #[test]
    fn the_particles_keep_the_order_of_their_birth() {
        assert!(op(false).access().keep_order);
    }
}
