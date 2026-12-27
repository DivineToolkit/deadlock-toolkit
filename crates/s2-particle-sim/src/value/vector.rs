use s2_particle::typed::VecInput;

use super::gradient::{color, Gradient};
use super::kinds::vector_kind_name;
use super::scope::{Now, Scope, Setup, Span};
use super::{FloatReader, FloatValue};
use crate::attribute::Attribute;
use crate::math::{add, finite, mul, scale, sub, Vec3};
use crate::random::Random;

/// A vector input, ready to evaluate.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorValue {
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// A stored vector, or a colour as 0 to 1.
    Literal(Vec3),
    Components(Box<[FloatValue; 3]>),
    /// A float input's place between `from` and `to` picks the vector.
    Along {
        input: Box<FloatValue>,
        from: f32,
        to: f32,
        path: Path,
    },
    Point(OfPoint),
    Particle(OfParticle),
    Random(Draw),
}

#[derive(Debug, Clone, PartialEq)]
enum Path {
    Line { from: Vec3, to: Vec3, clamped: bool },
    Colors(Gradient),
}

/// What a control point gives.
#[derive(Debug, Clone, Copy, PartialEq)]
enum OfPoint {
    Position {
        point: usize,
        scale: Vec3,
    },
    /// A place in its own space.
    Place {
        point: usize,
        at: Vec3,
    },
    Direction {
        point: usize,
        along: Vec3,
    },
    Between {
        point: usize,
        from: usize,
    },
}

/// What only a particle has.
#[derive(Debug, Clone, Copy, PartialEq)]
enum OfParticle {
    Vector(Scaled),
    InitialVector(Scaled),
    Velocity { scale: Vec3 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Scaled {
    attribute: Option<Attribute>,
    by: Vec3,
}

/// An even draw per component and particle, new at every evaluation (`C21E0`).
#[derive(Debug, Clone, PartialEq)]
struct Draw {
    min: Vec3,
    max: Vec3,
    /// Added to it.
    offset: Option<Scaled>,
}

impl From<Vec3> for VectorValue {
    fn from(v: Vec3) -> Self {
        VectorValue { kind: Kind::Literal(v) }
    }
}

impl VectorValue {
    /// The error names the kind not evaluated.
    pub(crate) fn new(input: &VecInput, setup: &mut Setup) -> Result<VectorValue, String> {
        let vector = |v: &[f64; 3]| v.map(finite);
        let mut along = |input: &s2_particle::typed::FloatInput, range: &[f64; 2], path: Path| {
            let [from, to] = range.map(finite);
            Ok::<_, String>(Kind::Along { input: Box::new(FloatValue::new(input, setup)?), from, to, path })
        };
        let line = |[from, to]: &[[f64; 3]; 2], clamped| Path::Line { from: vector(from), to: vector(to), clamped };
        let kind = match input {
            VecInput::Literal(v) => Kind::Literal(vector(v)),
            VecInput::LiteralColor(c) => Kind::Literal(color(c.rgb)),
            VecInput::Invalid => {
                setup.unproven.push("PVEC_TYPE_INVALID counts as 0");
                Kind::Literal([0.0; 3])
            }
            VecInput::Components(c) => {
                let [x, y, z] = c.as_ref();
                Kind::Components(Box::new([FloatValue::new(x, setup)?, FloatValue::new(y, setup)?, FloatValue::new(z, setup)?]))
            }
            VecInput::Gradient { input, range, gradient } => along(input, range, Path::Colors(Gradient::new(gradient)))?,
            VecInput::InterpClamped { input, range, output } => along(input, range, line(output, true))?,
            VecInput::InterpOpen { input, range, output } => along(input, range, line(output, false))?,
            VecInput::ControlPoint { control_point, scale } => Kind::Point(OfPoint::Position { point: Setup::point(*control_point), scale: vector(scale) }),
            VecInput::ControlPointRelativePosition { control_point, position } => {
                Kind::Point(OfPoint::Place { point: Setup::point(*control_point), at: vector(position) })
            }
            VecInput::ControlPointRelativeDir { control_point, direction } => {
                Kind::Point(OfPoint::Direction { point: Setup::point(*control_point), along: vector(direction) })
            }
            VecInput::ControlPointDelta { control_point, delta_control_point } => {
                Kind::Point(OfPoint::Between { point: Setup::point(*control_point), from: Setup::point(*delta_control_point) })
            }
            VecInput::ParticleInitialVector { attribute, scale } if !setup.initializing() => {
                Kind::Particle(OfParticle::InitialVector(Scaled { attribute: setup.attribute(*attribute, true), by: vector(scale) }))
            }
            VecInput::ParticleInitialVector { attribute, scale } => {
                Kind::Particle(OfParticle::Vector(Scaled { attribute: setup.attribute(*attribute, true), by: vector(scale) }))
            }
            VecInput::ParticleVector { attribute, scale } => {
                Kind::Particle(OfParticle::Vector(Scaled { attribute: setup.attribute(*attribute, false), by: vector(scale) }))
            }
            VecInput::ParticleVelocity { scale } => {
                setup.reads |= Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
                Kind::Particle(OfParticle::Velocity { scale: vector(scale) })
            }
            VecInput::Random { min, max } => Kind::Random(Draw { min: vector(min), max: vector(max), offset: None }),
            VecInput::RandomOffset { min, max, attribute, scale } => {
                let offset = Some(Scaled { attribute: setup.attribute(*attribute, false), by: vector(scale) });
                Kind::Random(Draw { min: vector(min), max: vector(max), offset })
            }
            other => return Err(vector_kind_name(other).to_owned()),
        };
        Ok(VectorValue { kind })
    }

    /// The value of an input that is a plain vector.
    pub fn literal(&self) -> Option<Vec3> {
        match &self.kind {
            Kind::Literal(v) => Some(*v),
            Kind::Components(c) => {
                let [x, y, z] = c.as_ref();
                Some([x.literal()?, y.literal()?, z.literal()?])
            }
            _ => None,
        }
    }

    /// Whether it is something each particle has of its own, types 3 to 6 (`396050`).
    pub fn is_of_particle(&self) -> bool {
        matches!(self.kind, Kind::Particle(_))
    }

    /// The value for the system as a whole; what only a particle has is 0.
    pub fn collection(&self, cx: &mut impl Scope) -> Vec3 {
        match &self.kind {
            Kind::Literal(v) => *v,
            Kind::Components(c) => c.each_ref().map(|f| f.collection(cx)),
            Kind::Along { input, from, to, path } => path.at((input.collection(cx) - from) / (to - from)),
            Kind::Point(p) => p.at(&cx.now()),
            Kind::Particle(_) => [0.0; 3],
            Kind::Random(d) => {
                let drawn = d.four(cx.random())[0];
                d.moved(&cx.now(), 0, drawn)
            }
        }
    }

    /// Starts reading for the particles the function was called for, always up to the last one there is. The engine starts
    /// at the group of four the first is in (`BFFF0`).
    pub fn reader(&self, cx: &mut impl Scope) -> VectorReader<'_> {
        let span = cx.now().span;
        self.over(cx, Span { first: span.first & !3, end: usize::MAX, ..span }, 0)
    }

    /// The same as if the first of the particles were number 0 of the system, as some initializers read.
    pub fn reader_from_zero(&self, cx: &mut impl Scope) -> VectorReader<'_> {
        let span = cx.now().span;
        self.over(cx, Span { first: 0, end: usize::MAX, ..span }, span.first)
    }

    fn over(&self, cx: &mut impl Scope, span: Span, back: usize) -> VectorReader<'_> {
        let reading = match &self.kind {
            Kind::Literal(v) => Reading::Same(*v),
            Kind::Components(c) => Reading::Components(c.each_ref().map(|f| f.over(cx, span, 0))),
            Kind::Along { input, from, to, path } => Reading::Along { input: input.over(cx, span, 0), from: *from, to: *to, path },
            Kind::Point(p) => Reading::Same(p.at(&cx.now())),
            Kind::Particle(p) => Reading::Particle(*p),
            Kind::Random(d) => Reading::Random(d),
        };
        VectorReader { reading, back, group: None, four: [[0.0; 3]; 4] }
    }
}

/// Reads a vector input for one particle after another, in index order. The first question in a group of four evaluates
/// all four (`BF660`), and some kinds draw then.
#[derive(Debug, Clone)]
pub struct VectorReader<'v> {
    reading: Reading<'v>,
    back: usize,
    /// The group of four read last.
    group: Option<usize>,
    four: [Vec3; 4],
}

#[derive(Debug, Clone)]
enum Reading<'v> {
    Same(Vec3),
    Components([FloatReader<'v>; 3]),
    Along { input: FloatReader<'v>, from: f32, to: f32, path: &'v Path },
    Particle(OfParticle),
    Random(&'v Draw),
}

impl VectorReader<'_> {
    pub fn at(&mut self, cx: &mut impl Scope, i: usize) -> Vec3 {
        if let Reading::Same(v) = self.reading {
            return v;
        }
        let i = i.saturating_sub(self.back);
        if self.group != Some(i / 4) {
            (self.group, self.four) = (Some(i / 4), self.reading.four(cx, i & !3));
        }
        self.four[i % 4]
    }
}

impl Reading<'_> {
    fn four(&self, cx: &mut impl Scope, first: usize) -> [Vec3; 4] {
        let drawn = if let Reading::Random(d) = self { d.four(cx.random()) } else { [[0.0; 3]; 4] };
        let cx = &*cx;
        std::array::from_fn(|k| {
            let i = first + k;
            match self {
                Reading::Same(v) => *v,
                Reading::Components(c) => c.each_ref().map(|f| f.at(cx, i)),
                Reading::Along { input, from, to, path } => path.at((input.at(cx, i) - from) / (to - from)),
                Reading::Particle(p) => p.at(&cx.now(), i),
                Reading::Random(d) => d.moved(&cx.now(), i, drawn[k]),
            }
        })
    }
}

impl Path {
    fn at(&self, t: f32) -> Vec3 {
        match self {
            Path::Line { from, to, clamped } => {
                let t = if *clamped { t.clamp(0.0, 1.0) } else { t };
                add(*from, scale(sub(*to, *from), t))
            }
            Path::Colors(g) => g.at(t),
        }
    }
}

impl OfPoint {
    fn at(self, now: &Now<'_>) -> Vec3 {
        let position = |i| now.points.get(i).position;
        match self {
            OfPoint::Position { point, scale } => mul(scale, position(point)),
            OfPoint::Place { point, at: [x, y, z] } => {
                let p = now.points.get(point);
                std::array::from_fn(|i| (p.position[i] + p.left[i] * y) + (p.up[i] * z + p.forward[i] * x))
            }
            OfPoint::Direction { point, along: [x, y, z] } => {
                let p = now.points.get(point);
                std::array::from_fn(|i| p.up[i] * z + (p.left[i] * y + p.forward[i] * x))
            }
            OfPoint::Between { point, from } => sub(position(point), position(from)),
        }
    }
}

impl OfParticle {
    fn at(self, now: &Now<'_>, i: usize) -> Vec3 {
        let particles = now.particles;
        match self {
            OfParticle::Vector(s) => s.of(|a| particles.vector(a, i)),
            OfParticle::InitialVector(s) => s.of(|a| particles.initial_vector(a, i)),
            // The engine does not guard the step; without one nothing moves.
            OfParticle::Velocity { .. } if now.time.dt == 0.0 => [0.0; 3],
            OfParticle::Velocity { scale: by } => {
                let moved = sub(particles.vector(Attribute::POSITION, i), particles.vector(Attribute::PREVIOUS_POSITION, i));
                mul(scale(by, 1.0 / now.time.dt), moved)
            }
        }
    }
}

impl Scaled {
    fn of(self, get: impl Fn(Attribute) -> Vec3) -> Vec3 {
        self.attribute.map_or([0.0; 3], |a| mul(self.by, get(a)))
    }
}

impl Draw {
    /// The draws of four neighbours: four numbers for x, four for y, four for z (`C21E0`). A range without extent takes none.
    fn four(&self, random: &mut Random) -> [Vec3; 4] {
        let [x, y, z] = sub(self.min, self.max);
        if x * x + y * y + z * z <= 1.192_092_9e-7 {
            return [self.min; 4];
        }
        let first = random.reserve(12);
        std::array::from_fn(|lane| {
            std::array::from_fn(|k| {
                let r = random.drawn(first.wrapping_add((4 * k + lane) as i32));
                r * (self.max[k] - self.min[k]) + self.min[k]
            })
        })
    }

    fn moved(&self, now: &Now<'_>, i: usize, drawn: Vec3) -> Vec3 {
        self.offset.map_or(drawn, |o| add(drawn, o.of(|a| now.particles.vector(a, i))))
    }
}

#[cfg(test)]
mod tests {
    use s2_particle::typed::{Color, FloatInput, FloatMap, FloatSource};
    use s2_particle::List;

    use super::super::still::Still;
    use super::*;
    use crate::attribute::AttributeSet;
    use crate::point::ControlPoint;

    fn read(input: &VecInput) -> VectorValue {
        VectorValue::new(input, &mut Setup::new(List::Operators, 14, 0)).unwrap()
    }

    /// The value for particle 0, and for the system.
    fn both(s: &mut Still, input: &VecInput) -> [Vec3; 2] {
        let v = read(input);
        let mut reader = v.reader(s);
        [reader.at(s, 0), v.collection(s)]
    }

    fn age() -> FloatInput {
        FloatInput { source: FloatSource::CollectionAge, map: FloatMap::Direct }
    }

    #[test]
    fn stored_vectors_and_components() {
        let mut s = Still::new(1);
        s.time.current = 4.0;
        assert_eq!(read(&VecInput::LiteralColor(Color::rgb(255, 0, 51))).literal(), Some([1.0, 0.0, 51.0 * (1.0 / 255.0)]));
        let parts = |z| VecInput::Components(Box::new([FloatInput::literal(1.0), FloatInput::literal(2.0), z]));
        assert_eq!(read(&parts(FloatInput::literal(3.0))).literal(), Some([1.0, 2.0, 3.0]));
        assert_eq!(read(&parts(age())).literal(), None);
        assert_eq!(both(&mut s, &parts(age())), [[1.0, 2.0, 4.0]; 2]);
    }

    #[test]
    fn control_points() {
        let mut s = Still::new(1);
        // Turned a quarter to the left.
        let turned = ControlPoint { position: [10.0, 20.0, 30.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
        s.points.set(1, turned, 0.0);
        s.points.set(2, ControlPoint::at([1.0, 2.0, 3.0]), 0.0);
        let v = [1.0, 2.0, 3.0];
        assert_eq!(both(&mut s, &VecInput::ControlPoint { control_point: 1, scale: v }), [[10.0, 40.0, 90.0]; 2]);
        assert_eq!(both(&mut s, &VecInput::ControlPointRelativePosition { control_point: 1, position: v }), [[8.0, 21.0, 33.0]; 2]);
        assert_eq!(both(&mut s, &VecInput::ControlPointRelativeDir { control_point: 1, direction: v }), [[-2.0, 1.0, 3.0]; 2]);
        assert_eq!(both(&mut s, &VecInput::ControlPointDelta { control_point: 1, delta_control_point: 2 }), [[9.0, 18.0, 27.0]; 2]);
    }

    #[test]
    fn what_is_no_number_goes_through() {
        let mut s = Still::new(1);
        s.points.place(1, [f32::NAN, f32::INFINITY, 1.0], 0.0);
        let [one, whole] = both(&mut s, &VecInput::ControlPoint { control_point: 1, scale: [1.0, -1.0, 1.0] });
        assert!(one[0].is_nan() && whole[0].is_nan());
        assert_eq!([one[1], one[2], whole[1], whole[2]], [f32::NEG_INFINITY, 1.0, f32::NEG_INFINITY, 1.0]);
    }

    #[test]
    fn what_a_particle_has_is_0_for_the_system() {
        let mut s = Still::new(1);
        s.particles.set_vector(Attribute::TINT, 0, [0.5, 1.0, 2.0]);
        s.particles.keep_initial(0..1);
        s.particles.set_vector(Attribute::TINT, 0, [4.0, 5.0, 6.0]);
        let scale = [2.0, 3.0, 4.0];
        let initial = VecInput::ParticleInitialVector { attribute: 6, scale };
        assert_eq!(both(&mut s, &VecInput::ParticleVector { attribute: 6, scale }), [[8.0, 15.0, 24.0], [0.0; 3]]);
        assert_eq!(both(&mut s, &initial), [[1.0, 3.0, 8.0], [0.0; 3]]);
        let mut setup = Setup::new(List::Initializers, 14, 0);
        let v = VectorValue::new(&initial, &mut setup).unwrap();
        assert_eq!(v.reader(&mut s).at(&mut s, 0), [8.0, 15.0, 24.0]);
        assert_eq!((setup.reads, setup.initial), (AttributeSet::EMPTY, AttributeSet::EMPTY));
        s.particles.set_vector(Attribute::POSITION, 0, [1.0, 2.0, 3.0]);
        s.particles.set_vector(Attribute::PREVIOUS_POSITION, 0, [0.0, 0.0, 1.0]);
        s.time.dt = 0.5;
        assert_eq!(both(&mut s, &VecInput::ParticleVelocity { scale }), [[4.0, 12.0, 16.0], [0.0; 3]]);
        s.time.dt = 0.0;
        assert_eq!(both(&mut s, &VecInput::ParticleVelocity { scale }), [[0.0; 3]; 2]);
    }

    #[test]
    fn along_a_line_or_a_gradient() {
        let mut s = Still::new(1);
        s.time.current = 6.0;
        let (range, output) = ([2.0, 4.0], [[0.0, 10.0, 0.0], [1.0, 20.0, -4.0]]);
        assert_eq!(both(&mut s, &VecInput::InterpClamped { input: Box::new(age()), range, output }), [[1.0, 20.0, -4.0]; 2]);
        assert_eq!(both(&mut s, &VecInput::InterpOpen { input: Box::new(age()), range, output }), [[2.0, 30.0, -8.0]; 2]);
        let gradient = super::super::gradient::stored(&[(0.0, [0, 0, 255]), (1.0, [255, 0, 0])]);
        let input = |range| VecInput::Gradient { input: Box::new(age()), range, gradient: gradient.clone() };
        assert_eq!(both(&mut s, &input([5.0, 7.0])), [[127.0, 0.0, 127.0].map(|c| c * (1.0 / 255.0)); 2]);
        // A range without extent is past its end.
        assert_eq!(both(&mut s, &input([5.0; 2])), [[1.0, 0.0, 0.0]; 2]);
        assert_eq!(
            both(&mut s, &VecInput::InterpOpen { input: Box::new(age()), range: [5.0; 2], output }),
            [[f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY]; 2]
        );
    }

    // C21E0
    #[test]
    fn random_vectors_take_twelve_numbers_for_four_neighbours() {
        let mut s = Still::new(6);
        let v = read(&VecInput::Random { min: [0.0; 3], max: [1.0, 2.0, 4.0] });
        let mut reader = v.reader(&mut s);
        assert_eq!(s.random.queries(), 0);
        let got: Vec<Vec3> = (0..6).map(|i| reader.at(&mut s, i)).collect();
        assert_eq!(s.random.queries(), 24);
        let r = |k: i32| s.random.at(7 + k);
        let want = [(0, 0), (0, 1), (0, 2), (0, 3), (12, 0), (12, 1)].map(|(base, lane)| [r(base + lane), r(base + 4 + lane) * 2.0, r(base + 8 + lane) * 4.0]);
        assert_eq!(got, want);
        let want = [r(24), r(28) * 2.0, r(32) * 4.0];
        assert_eq!(v.collection(&mut s), want);
        assert_eq!(s.random.queries(), 36);
        let still = read(&VecInput::Random { min: [3.0; 3], max: [3.0, 3.0, 3.0001] });
        assert_eq!((still.collection(&mut s), s.random.queries()), ([3.0; 3], 36));
        let along_z = read(&VecInput::Random { min: [0.0; 3], max: [0.0, 0.0, 1.0] });
        let z = s.random.at(7 + 36 + 8);
        assert_eq!((along_z.collection(&mut s), s.random.queries()), ([0.0, 0.0, z], 48));
    }

    #[test]
    fn random_offsets_add_the_attribute_of_the_particle() {
        let mut s = Still::new(2);
        s.particles.set_vector(Attribute::TINT, 0, [1.0; 3]);
        s.particles.set_vector(Attribute::TINT, 1, [2.0; 3]);
        let v = read(&VecInput::RandomOffset { min: [5.0; 3], max: [5.0; 3], attribute: 6, scale: [1.0, 10.0, 100.0] });
        let mut reader = v.reader(&mut s);
        assert_eq!([reader.at(&mut s, 0), reader.at(&mut s, 1)], [[6.0, 15.0, 105.0], [7.0, 25.0, 205.0]]);
        assert_eq!(v.collection(&mut s), [6.0, 15.0, 105.0]);
    }

    // BFFF0, BF660
    #[test]
    fn four_neighbours_are_evaluated_at_once_from_the_start_of_their_group() {
        let mut s = Still::new(8);
        s.span = Span { first: 6, end: 7, number: 100, ..Span::default() };
        let number = FloatInput { source: FloatSource::ParticleNumber { reverse: false }, map: FloatMap::Direct };
        let parts = VecInput::Components(Box::new([number.clone(), number.clone(), number]));
        let v = VectorValue::new(&parts, &mut Setup::new(List::Initializers, 14, 0)).unwrap();
        assert_eq!(v.reader(&mut s).at(&mut s, 6), [102.0; 3]);
        assert_eq!(v.reader_from_zero(&mut s).at(&mut s, 6), [100.0; 3]);
        s.span = Span::default();
        let tint = read(&VecInput::ParticleVector { attribute: 6, scale: [1.0; 3] });
        let mut reader = tint.reader(&mut s);
        (0..8).for_each(|i| s.particles.set_vector(Attribute::TINT, i, [1.0; 3]));
        reader.at(&mut s, 0);
        (0..8).for_each(|i| s.particles.set_vector(Attribute::TINT, i, [2.0; 3]));
        assert_eq!([3, 4].map(|i| reader.at(&mut s, i)), [[1.0; 3], [2.0; 3]]);
    }

    #[test]
    fn unknown_kinds_are_named() {
        let camera = s2_particle::typed::EnumValue::named("ParticleVecType_t", "PVEC_TYPE_CLOSEST_CAMERA_POSITION").unwrap();
        let error = |input: &VecInput| VectorValue::new(input, &mut Setup::new(List::Operators, 14, 0)).unwrap_err();
        assert_eq!(error(&VecInput::Other(camera)), "PVEC_TYPE_CLOSEST_CAMERA_POSITION");
        let inner = FloatInput { source: FloatSource::Other(camera), map: FloatMap::Direct };
        assert_eq!(error(&VecInput::InterpOpen { input: Box::new(inner), range: [0.0; 2], output: [[0.0; 3]; 2] }), "PVEC_TYPE_CLOSEST_CAMERA_POSITION");
    }
}
