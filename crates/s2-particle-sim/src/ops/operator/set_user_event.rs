// Tells the children when a value of a particle rises to one edge or falls to another.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetUserEvent", list: List::Operators, engine: &[0x20F180, 0x20F080, 0x20EF50, 0x20EF30], notes: &[], build };

struct Edges {
    input: FloatValue,
    rising: FloatValue,
    rises: Events,
    falling: FloatValue,
    falls: Events,
    /// Its own bit of [`Attribute::EVENT_STATES`], set while the value is up.
    bit: i32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let bit = 1i32.wrapping_shl(b.ordinal());
    let input = b.float_input("m_flInput")?;
    let rising = b.float_input("m_flRisingEdge")?;
    let rises = told(b.choice("m_nRisingEventType")?);
    let falling = b.float_input("m_flFallingEdge")?;
    let falls = told(b.choice("m_nFallingEventType")?);
    Ok(Built::operator(Edges { input, rising, rises, falling, falls, bit }))
}

/// No event is told to nobody, not even to a child that answers none.
fn told(event: i64) -> Events {
    if event == 0 {
        Events::NONE
    } else {
        Events::from_bits(event)
    }
}

/// Four particles.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Four {
    state: [i32; 4],
    rose: [bool; 4],
    fell: [bool; 4],
}

/// The game compares the bit with 1, so only the first function of a system ever finds it set. One that is up rises
/// again beside one that rises.
fn cross(bit: i32, mut state: [i32; 4], up: [bool; 4], down: [bool; 4]) -> Four {
    let was = state.map(|s| s & bit == 1);
    let any = (0..4).any(|k| up[k] && !was[k]);
    let rose = up.map(|up| up && any);
    let fell = std::array::from_fn(|k| down[k] && was[k]);
    for k in 0..4 {
        if rose[k] {
            state[k] |= bit;
        }
        if fell[k] {
            state[k] &= !bit;
        }
    }
    Four { state, rose, fell }
}

impl Operator for Edges {
    type State = ();

    fn access(&self) -> Access {
        let states = Attribute::EVENT_STATES.set();
        Access { reads: states, writes: states, ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        // Without a child to tell nothing is marked either (`20F080`).
        if !cx.answers(self.rises | self.falls) {
            return;
        }
        let (input, rising, falling) = (self.input.reader(cx), self.rising.reader(cx), self.falling.reader(cx));
        let (mut rose, mut fell) = (Vec::new(), Vec::new());
        for first in (0..cx.particles.lanes()).step_by(4) {
            let lanes: [usize; 4] = std::array::from_fn(|k| first + k);
            let state = lanes.map(|i| cx.particles.int(Attribute::EVENT_STATES, i));
            let (up, down) = (lanes.map(|i| rising.at(cx, i) <= input.at(cx, i)), lanes.map(|i| input.at(cx, i) <= falling.at(cx, i)));
            let four = cross(self.bit, state, up, down);
            for (k, i) in lanes.into_iter().enumerate() {
                cx.particles.set(Attribute::EVENT_STATES, i, Cell::Int(four.state[k]));
                if four.rose[k] {
                    rose.push(i);
                }
                if four.fell[k] {
                    fell.push(i);
                }
            }
        }
        cx.raise_all(self.falls, fell);
        cx.raise_all(self.rises, rose);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [bool; 4] = [false; 4];
    const ALL: [bool; 4] = [true; 4];

    // 20FAA7 to 20FC1B
    #[test]
    fn rises_once_and_falls_once() {
        let up = cross(1, [0; 4], [true, false, true, false], NONE);
        assert_eq!(up, Four { state: [1, 0, 1, 0], rose: [true, false, true, false], fell: NONE });
        assert_eq!(cross(1, [1; 4], ALL, NONE), Four { state: [1; 4], rose: NONE, fell: NONE });
        let down = cross(1, up.state, NONE, ALL);
        assert_eq!(down, Four { state: [0; 4], rose: NONE, fell: [true, false, true, false] });
    }

    #[test]
    fn one_that_is_up_rises_again_beside_one_that_rises() {
        assert_eq!(cross(1, [1, 0, 1, 1], [true, true, true, false], NONE).rose, [true, true, true, false]);
    }

    #[test]
    fn falls_by_what_it_was_before() {
        assert_eq!(
            cross(1, [0, 1, 1, 1], [true, false, false, true], ALL),
            Four { state: [1, 0, 0, 0], rose: [true, false, false, true], fell: [false, true, true, true] }
        );
    }

    #[test]
    fn no_event_is_not_what_a_child_without_one_answers() {
        assert!(!told(0).has_any(Events::from_bits(0)) && told(64) == Events::from_bits(64));
    }

    #[test]
    fn a_second_function_never_finds_its_bit() {
        assert_eq!(cross(2, [3; 4], ALL, ALL), Four { state: [3; 4], rose: ALL, fell: NONE });
    }
}
