// Puts a control point at a random place, again and again if asked, on its own or as seen from another one.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetRandomControlPointPosition", list: List::PreEmission, engine: &[0x283F20, 0x283E10, 0x283F00], notes: &[], build };

struct Place {
    point: usize,
    from: usize,
    world: bool,
    orient: bool,
    /// Seconds until the next place; below 0 there is none.
    rate: FloatValue,
    part: FloatValue,
    min: Vec3,
    max: Vec3,
}

/// When the place was last drawn, and the place.
#[derive(Debug, Clone)]
struct Drawn {
    at: f32,
    place: Vec3,
}

impl Default for Drawn {
    fn default() -> Self {
        Drawn { at: -f32::MAX, place: [0.0; 3] }
    }
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = b.int("m_nCP1")?.clamp(0, 63) as usize;
    let from = b.int("m_nHeadLocation")?.clamp(0, 63) as usize;
    let world = b.bool("m_bUseWorldLocation")?;
    let orient = b.bool("m_bOrient")?;
    let rate = b.float_input("m_flReRandomRate")?;
    let part = b.float_input_or("m_flInterpolation", 1.0)?;
    let (min, max) = (b.vector("m_vecCPMinPos")?, b.vector("m_vecCPMaxPos")?);
    Ok(Built::operator(Place { point, from, world, orient, rate, part, min, max }))
}

impl Place {
    fn between(&self, draws: [f32; 3]) -> Vec3 {
        std::array::from_fn(|k| (self.max[k] - self.min[k]) * draws[k] + self.min[k])
    }

    /// Draws a place if the time for one has come.
    fn draw(&self, state: &mut Drawn, now: f32, rate: f32, draws: impl FnOnce() -> [f32; 3]) {
        if now >= state.at + rate {
            state.place = self.between(draws());
            state.at = if rate < 0.0 { f32::MAX } else { now };
        }
    }
}

/// A place as seen from a control point.
fn seen_from(at: &ControlPoint, [x, y, z]: Vec3) -> Vec3 {
    std::array::from_fn(|k| (at.left[k] * y + at.position[k]) + (at.forward[k] * x + at.up[k] * z))
}

/// The engine's table is read twice as far along the seed as elsewhere.
fn three(random: &mut Random) -> [f32; 3] {
    let (seed, first) = (random.seed(), random.reserve(3));
    [0, 1, 2].map(|k| random.drawn(seed.wrapping_add(first).wrapping_add(k)))
}

impl Operator for Place {
    type State = Drawn;

    fn access(&self) -> Access {
        Access::default()
    }

    /// The engine draws a place already here, for the time until the first step.
    fn create(&self, random: &mut Random) -> Drawn {
        Drawn { place: self.between(three(random)), ..Drawn::default() }
    }

    // `283ED7`
    fn begin(&self, state: &mut Drawn, cx: &mut StepCx) {
        if self.world {
            cx.place_point(self.point, state.place);
        }
    }

    /// The class has none.
    fn restart(&self, _: &mut Drawn, _: &mut StepCx) {}

    // The strength is not used.
    fn run(&self, state: &mut Drawn, cx: &mut StepCx, _: f32) {
        let part = self.part.collection(cx);
        let part = if state.at == -f32::MAX { 1.0 } else { part };
        let rate = self.rate.collection(cx);
        let now = cx.points.get(self.point).position;
        self.draw(state, cx.time.current, rate, || three(&mut cx.random));
        let goal = if self.world { state.place } else { seen_from(&cx.points.get(self.from), state.place) };
        cx.place_point(self.point, std::array::from_fn(|k| (goal[k] - now[k]) * part + now[k]));
        if self.orient && !self.world {
            let from = cx.points.get(self.from);
            cx.orient_point(self.point, [from.forward, from.left, from.up]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> Place {
        Place { point: 1, from: 0, world: true, orient: false, rate: 0.0.into(), part: 1.0.into(), min: [0.0, -2.0, 4.0], max: [4.0, 2.0, 4.0] }
    }

    // 2849A8 to 284A35
    #[test]
    fn between_the_two_corners() {
        assert_eq!(place().between([0.5, 0.25, 0.9]), [2.0, -1.0, 4.0]);
        assert_eq!(place().between([0.0; 3]), [0.0, -2.0, 4.0]);
    }

    // 284983 to 284A4F
    #[test]
    fn again_after_the_time_and_only_once_below_zero() {
        let (p, mut s) = (place(), Drawn::default());
        p.draw(&mut s, 0.0, 1.0, || [1.0; 3]);
        assert_eq!((s.at, s.place), (0.0, [4.0, 2.0, 4.0]));
        p.draw(&mut s, 0.5, 1.0, || [0.0; 3]);
        assert_eq!(s.place, [4.0, 2.0, 4.0]);
        p.draw(&mut s, 1.0, 1.0, || [0.0; 3]);
        assert_eq!((s.at, s.place), (1.0, [0.0, -2.0, 4.0]));
        let mut once = Drawn::default();
        p.draw(&mut once, 0.0, -1.0, || [0.5; 3]);
        p.draw(&mut once, 100.0, -1.0, || [1.0; 3]);
        assert_eq!((once.at, once.place), (f32::MAX, [2.0, 0.0, 4.0]));
    }

    // 284AE7 to 284B71
    #[test]
    fn seen_from_the_other_point() {
        let mut at = ControlPoint::at([10.0, 20.0, 30.0]);
        (at.forward, at.left, at.up) = ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        assert_eq!(seen_from(&at, [1.0, 2.0, 3.0]), [13.0, 21.0, 32.0]);
    }
}
