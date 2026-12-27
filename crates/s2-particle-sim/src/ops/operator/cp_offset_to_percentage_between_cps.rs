// Puts a control point as far along an offset from another as a third is between two more.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_CPOffsetToPercentageBetweenCPs", list: List::Operators, engine: &[0x1F11B0, 0x1F1110, 0x364A20, 0x3649C0], notes: &[], build };

struct Offset {
    input: [f32; 2],
    bias: f32,
    start: usize,
    end: usize,
    from: usize,
    place: usize,
    out: usize,
    radial: bool,
    scaled: bool,
    offset: Vec3,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut point = |field| Ok::<_, BuildError>(b.int(field)?.clamp(0, 63) as usize);
    let [start, end, from, place, out] = [point("m_nStartCP")?, point("m_nEndCP")?, point("m_nOffsetCP")?, point("m_nInputCP")?, point("m_nOuputCP")?];
    Ok(Built::operator(Offset {
        input: [b.float("m_flInputMin")?, b.float("m_flInputMax")?],
        bias: b.float("m_flInputBias")?,
        start,
        end,
        from,
        place,
        out,
        radial: b.bool("m_bRadialCheck")?,
        scaled: b.bool("m_bScaleOffset")?,
        offset: b.vector("m_vecOffset")?,
    }))
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    (a[2] * b[2] + a[1] * b[1]) + a[0] * b[0]
}

fn length(v: Vec3) -> f32 {
    dot(v, v).sqrt()
}

/// How far along the line from `start` to `end` the nearest place to `at` is; 0 when the line has no length.
fn along(at: Vec3, start: Vec3, end: Vec3) -> f32 {
    let line = math::sub(end, start);
    let square = dot(line, line);
    if square >= 1e-5 {
        (dot(line, at) - dot(line, start)) / square
    } else {
        0.0
    }
}

/// Bends a share towards 1 for a bias above a half and towards 0 below.
fn biased(share: f32, bias: f32) -> f32 {
    let bias = if bias >= f32::MIN_POSITIVE { bias.min(1.0) } else { f32::MIN_POSITIVE };
    share / ((1.0 / bias - 2.0) * (1.0 - share) + 1.0)
}

impl Offset {
    fn result(&self, [start, end, from, at]: [Vec3; 4]) -> Vec3 {
        let whole = length(math::sub(start, end));
        let offset = if self.scaled { math::scale(self.offset, whole) } else { self.offset };
        let part = if self.radial { 1.0 / (whole / (length(math::sub(start, at)) + f32::EPSILON)) } else { along(at, start, end) };
        let [min, max] = self.input;
        let share = if min == max { f32::from(u8::from(part - max >= 0.0 || part.is_nan())) } else { math::saturate((part - min) / (max - min)) };
        math::add(math::scale(offset, biased(share, self.bias)), from)
    }
}

impl Operator for Offset {
    type State = ();

    fn access(&self) -> Access {
        Access::default()
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let places = [self.start, self.end, self.from, self.place].map(|p| cx.points.get(p).position);
        cx.place_point(self.out, self.result(places));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: Offset =
        Offset { input: [0.0, 1.0], bias: 0.5, start: 0, end: 1, from: 2, place: 3, out: 4, radial: false, scaled: false, offset: [8.0, 0.0, 0.0] };
    const PLACES: [Vec3; 4] = [[0.0; 3], [10.0, 0.0, 0.0], [0.0, 1.0, 0.0], [2.5, 7.0, 0.0]];

    // 364A20
    #[test]
    fn the_share_is_measured_along_the_line_or_as_a_distance() {
        assert_eq!(HALF.result(PLACES), [2.0, 1.0, 0.0]);
        let radial = Offset { radial: true, ..HALF }.result([PLACES[0], PLACES[1], PLACES[2], [0.0, 5.0, 0.0]]);
        assert!((radial[0] - 4.0).abs() < 1e-5, "{radial:?}");
        assert_eq!(Offset { scaled: true, ..HALF }.result(PLACES), [20.0, 1.0, 0.0]);
    }

    #[test]
    fn a_smaller_max_turns_it_round() {
        assert_eq!(Offset { input: [1.0, 0.0], ..HALF }.result(PLACES), [6.0, 1.0, 0.0]);
        let step = |at| Offset { input: [0.25; 2], ..HALF }.result([PLACES[0], PLACES[1], PLACES[2], [at, 0.0, 0.0]])[0];
        assert_eq!([step(2.4), step(2.5)], [0.0, 8.0]);
    }

    // 3649C0
    #[test]
    fn the_bias_bends_it() {
        assert_eq!([biased(0.5, 0.5), biased(1.0, 0.0), biased(0.5, 1.0)], [0.5, 1.0, 1.0]);
        assert!(biased(0.5, 0.0) < 1e-30 && biased(0.5, 0.25) == 0.25);
    }
}
