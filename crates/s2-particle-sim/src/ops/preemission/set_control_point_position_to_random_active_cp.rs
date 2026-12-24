// Now and then puts a control point where one of a range of others is, picked at random.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetControlPointPositionToRandomActiveCP", list: List::PreEmission, engine: &[0x2834A0, 0x2833D0, 0x360E0], notes: &[], build };

struct Pick {
    output: usize,
    /// The first point looked at and the one after the last.
    first: i32,
    end: i32,
    rate: FloatValue,
}

/// When it picks next.
#[derive(Debug, Clone, Copy)]
struct Next(f32);

impl Default for Next {
    fn default() -> Self {
        Next(f32::MIN_POSITIVE)
    }
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let number = b.int("m_nCP1")?;
    let output = usize::try_from(number).ok().filter(|&i| i < 64);
    let output = output.ok_or_else(|| BuildError(Reason::Field { field: format!("m_nCP1 = {number}") }))?;
    let first = b.int("m_nHeadLocationMin")?.clamp(0, 64);
    let end = b.int("m_nHeadLocationMax")?.clamp(0, 64);
    let rate = b.float_input("m_flResetRate")?;
    Ok(Built::operator(Pick { output, first, end, rate }))
}

/// A rate of nothing picks once and never again.
fn following(now: f32, rate: f32) -> f32 {
    if rate == 0.0 {
        f32::MAX
    } else {
        rate + now
    }
}

impl Operator for Pick {
    type State = Next;

    fn access(&self) -> Access {
        Access::default()
    }

    // The strength is not asked.
    fn run(&self, next: &mut Next, cx: &mut StepCx, _: f32) {
        if next.0 > cx.time.current {
            return;
        }
        next.0 = following(cx.time.current, self.rate.collection(cx));
        let given: Vec<usize> = (self.first..self.end).map(|i| i as usize).filter(|&i| cx.points.is_given(i)).collect();
        if given.is_empty() {
            return;
        }
        let pick = truncate(given.len() as f32 * cx.random.query()).max(0) as usize;
        if let Some(&point) = given.get(pick) {
            let position = cx.points.get(point).position;
            cx.place_point(self.output, position);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 28392C to 283946
    #[test]
    fn the_rate_is_the_time_to_the_next_pick() {
        assert_eq!(following(2.0, 0.5), 2.5);
        assert_eq!(following(2.0, 0.0), f32::MAX);
        assert_eq!(following(0.0, -1.0), -1.0);
    }

    // 2833D0
    #[test]
    fn nothing_is_picked_at_the_time_of_nothing() {
        assert!(Next::default().0 > 0.0);
    }
}
