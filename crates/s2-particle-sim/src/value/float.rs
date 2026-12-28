use s2_particle::typed::{EnumValue, FloatInput, FloatSource};

use super::bias::Bias;
use super::kinds::float_source_name;
use super::map::{Between, Map};
use super::noise::Noise;
use super::scope::{Now, Scope, Setup, Span};
use crate::attribute::{Attribute, AttributeKind};
use crate::math::{finite, sub, Vec3};
use crate::random::Random;
use crate::store::Cell;

/// A float input, ready to evaluate. Whether it is a number, a draw or follows the particle is its own business.
#[derive(Debug, Clone, PartialEq)]
pub struct FloatValue {
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Literal(f32),
    Random(Draw),
    Mapped(Box<(Source, Map)>),
}

/// Where a number comes from that goes through a map.
#[derive(Debug, Clone, PartialEq)]
enum Source {
    Age,
    /// Seconds since the stop, 0 before it.
    EndcapAge,
    PointComponent {
        point: usize,
        component: usize,
    },
    PointChangeAge(usize),
    PointSpeed(usize),
    Noise(Noise),
    Particle(OfParticle),
}

/// What only a particle has.
#[derive(Debug, Clone, Copy, PartialEq)]
enum OfParticle {
    PointDistance(usize),
    Age,
    AgeNormalized,
    Float(Option<Attribute>),
    InitialFloat(Option<Attribute>),
    Component {
        attribute: Option<Attribute>,
        component: usize,
    },
    Speed,
    /// Its number among all; one being initialized counts on from those emitted before (`5B308`).
    Number {
        reverse: bool,
        initializing: bool,
    },
    /// 0 for the first, 1 for the last; before version 12 the last stayed below 1.
    NumberNormalized {
        below_one: bool,
    },
    /// Its place in its rope as the last step left it (`6F5A0`).
    RopeSegment {
        reverse: bool,
    },
    RopeSegmentNormalized,
}

impl From<f32> for FloatValue {
    fn from(v: f32) -> Self {
        FloatValue { kind: Kind::Literal(v) }
    }
}

impl FloatValue {
    /// The error names the kind not evaluated.
    pub(crate) fn new(input: &FloatInput, setup: &mut Setup) -> Result<FloatValue, String> {
        let name = || float_source_name(&input.source);
        let source = match &input.source {
            FloatSource::Literal(v) => return Ok(finite(*v).into()),
            FloatSource::Invalid => {
                setup.unproven.push("PF_TYPE_INVALID counts as 0");
                return Ok(0.0.into());
            }
            FloatSource::Random { min, max, mode, sign_flip, .. } => {
                return Draw::value([*min, *max], None, *sign_flip, mode, setup).map_err(|e| name().to_owned() + &e)
            }
            FloatSource::RandomBiased { min, max, mode, sign_flip, bias, .. } => {
                return Draw::value([*min, *max], Some(Bias::new(bias)), *sign_flip, mode, setup).map_err(|e| name().to_owned() + &e)
            }
            FloatSource::CollectionAge => Source::Age,
            FloatSource::EndcapAge => Source::EndcapAge,
            FloatSource::ControlPoint { control_point, component } => {
                if *component > 2 {
                    setup.unproven.push("a control point has no fourth component and the game reads what was in memory");
                }
                Source::PointComponent { point: Setup::point(*control_point), component: (*component).clamp(0, 3) as usize }
            }
            FloatSource::ControlPointChangeAge { control_point } => Source::PointChangeAge(Setup::point(*control_point)),
            FloatSource::ControlPointSpeed { control_point } => Source::PointSpeed(Setup::point(*control_point)),
            FloatSource::ControlPointDistance { control_point } => Source::Particle(OfParticle::PointDistance(Setup::point(*control_point))),
            FloatSource::Noise(n) => {
                let noise = Noise::new(n);
                setup.reads |= noise.reads();
                Source::Noise(noise)
            }
            FloatSource::ParticleAge => {
                setup.reads |= Attribute::CREATION_TIME.set();
                Source::Particle(OfParticle::Age)
            }
            FloatSource::ParticleAgeNormalized => {
                setup.reads |= Attribute::CREATION_TIME.set() | Attribute::LIFETIME.set();
                Source::Particle(OfParticle::AgeNormalized)
            }
            FloatSource::ParticleInitialFloat { attribute } if !setup.initializing() => {
                Source::Particle(OfParticle::InitialFloat(setup.attribute(*attribute, true)))
            }
            FloatSource::ParticleInitialFloat { attribute } => Source::Particle(OfParticle::Float(setup.attribute(*attribute, true))),
            FloatSource::ParticleFloat { attribute } => Source::Particle(OfParticle::Float(setup.attribute(*attribute, false))),
            FloatSource::ParticleVectorComponent { attribute, component } => {
                // The engine lets 3 through and reads past the vector.
                Source::Particle(OfParticle::Component { attribute: setup.attribute(*attribute, false), component: (*component).clamp(0, 2) as usize })
            }
            FloatSource::ParticleSpeed => {
                setup.reads |= Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
                Source::Particle(OfParticle::Speed)
            }
            FloatSource::ParticleNumber { reverse } => Source::Particle(OfParticle::Number { reverse: *reverse, initializing: setup.initializing() }),
            FloatSource::ParticleNumberNormalized => Source::Particle(OfParticle::NumberNormalized { below_one: setup.behavior_version < 12 }),
            FloatSource::RopeSegment { reverse } => {
                setup.reads |= Attribute::ROPE_SEGMENT.set();
                Source::Particle(OfParticle::RopeSegment { reverse: *reverse })
            }
            FloatSource::RopeSegmentNormalized => {
                setup.reads |= Attribute::ROPE_SEGMENT.set();
                Source::Particle(OfParticle::RopeSegmentNormalized)
            }
            other => return Err(float_source_name(other).to_owned()),
        };
        let map = Map::new(&input.map)?;
        if let (true, Source::Particle(OfParticle::Float(Some(a))), Map::Direct) = (setup.initializing(), &source, &map) {
            if a.kind() == AttributeKind::Float && !a.is_angle() {
                setup.plain |= a.set();
            }
        }
        Ok(FloatValue { kind: Kind::Mapped(Box::new((source, map))) })
    }

    /// The value of an input that is a plain number.
    pub fn literal(&self) -> Option<f32> {
        match self.kind {
            Kind::Literal(v) => Some(v),
            _ => None,
        }
    }

    /// Whether particles can differ in it.
    pub fn varies(&self) -> bool {
        match &self.kind {
            Kind::Literal(_) => false,
            Kind::Random(_) => true,
            Kind::Mapped(m) => matches!(m.0, Source::Noise(_) | Source::Particle(_)),
        }
    }

    /// When the value stops changing and what it is from then on, as an emitter asks of its rate (`38CF90`); `None` when
    /// it never does or cannot tell.
    pub fn settles(&self) -> Option<[f32; 2]> {
        match &self.kind {
            Kind::Literal(v) => Some([0.0, *v]),
            Kind::Mapped(m) if matches!(m.0, Source::Age | Source::EndcapAge) => m.1.settles(),
            _ => None,
        }
    }

    /// The value for the system as a whole; what only a particle has is 0 (`59880`).
    pub fn collection(&self, cx: &mut impl Scope) -> f32 {
        self.collection_since(cx, 0.0)
    }

    /// The same with the system's age counted from `since` (`5D2E0`).
    pub fn collection_since(&self, cx: &mut impl Scope, since: f32) -> f32 {
        match &self.kind {
            Kind::Literal(v) => *v,
            Kind::Random(d) => d.collection(cx.random()),
            Kind::Mapped(m) => {
                let now = cx.now();
                let (source, map) = m.as_ref();
                match source {
                    Source::Noise(n) => map.apply(n.collection(&now)),
                    Source::Particle(_) => 0.0,
                    Source::Age => map.apply(now.time.current - since),
                    s => map.apply(s.at(&now, 0, &now.span)),
                }
            }
        }
    }

    /// Starts reading for the particles the function was called for. Make every reader before the loop, in the order the
    /// engine sets its inputs up: here a varying input takes its draws, and all but a particle's own plain attribute is
    /// evaluated (`5AE40`).
    pub fn reader(&self, cx: &mut impl Scope) -> FloatReader<'_> {
        let span = cx.now().span;
        self.over(cx, span, 0)
    }

    /// The same as if the first of the particles were number 0 of the system, as some initializers read: what differs
    /// between particles then comes from the oldest ones.
    pub fn reader_from_zero(&self, cx: &mut impl Scope) -> FloatReader<'_> {
        let span = cx.now().span;
        self.over(cx, span.at_zero(), span.first)
    }

    /// Evaluates for every particle there is and hands the values out from particle 0 on, as some initializers do.
    pub fn reader_of_all(&self, cx: &mut impl Scope) -> FloatReader<'_> {
        let span = cx.now().span;
        self.over(cx, Span { first: 0, end: usize::MAX, ..span }, span.first)
    }

    /// `back` is taken off every index the reader is asked for.
    pub(super) fn over(&self, cx: &mut impl Scope, span: Span, back: usize) -> FloatReader<'_> {
        let now = cx.now();
        let end = span.end.min(now.particles.len());
        let reading = match &self.kind {
            Kind::Literal(v) => Reading::Same(*v),
            Kind::Random(d) if d.mode == Mode::Varying => {
                let blocks = if span.first < end { (end - 1) / 4 - span.first / 4 + 1 } else { 0 };
                Reading::Varying { draw: d, block: span.first / 4, query: cx.random().reserve(blocks * d.queries()) }
            }
            Kind::Random(d) => Reading::Constant(d),
            Kind::Mapped(m) => match m.as_ref() {
                (Source::Particle(OfParticle::Float(Some(a))), Map::Direct) if a.kind() == AttributeKind::Float && !a.is_angle() => Reading::Live(*a),
                (source @ (Source::Noise(_) | Source::Particle(_)), map) => {
                    let end = end.min(span.asked).next_multiple_of(4);
                    Reading::Taken { first: span.first, values: (span.first..end).map(|i| map.apply(source.at(&now, i, &span))).collect() }
                }
                (source, map) => Reading::Same(map.apply(source.at(&now, 0, &span))),
            },
        };
        FloatReader { reading, back }
    }
}

/// Reads a float input for one particle after another.
#[derive(Debug, Clone)]
pub struct FloatReader<'v> {
    reading: Reading<'v>,
    back: usize,
}

#[derive(Debug, Clone)]
enum Reading<'v> {
    Same(f32),
    /// By the particle's id, which no function changes.
    Constant(&'v Draw),
    /// One draw for each four neighbours from `block` on.
    Varying {
        draw: &'v Draw,
        block: usize,
        query: i32,
    },
    /// The attribute as it is when asked: the engine points into the column.
    Live(Attribute),
    /// Evaluated at the start.
    Taken {
        first: usize,
        values: Vec<f32>,
    },
}

impl FloatReader<'_> {
    pub fn at(&self, cx: &impl Scope, i: usize) -> f32 {
        let i = i.saturating_sub(self.back);
        let now = cx.now();
        match &self.reading {
            Reading::Same(v) => *v,
            Reading::Constant(draw) => draw.constant(now.random, now.particles.int(Attribute::ID, i)),
            Reading::Varying { draw, block, query } => {
                let past = (i / 4).saturating_sub(*block) * draw.queries();
                draw.varying(now.random, query.wrapping_add(past as i32))
            }
            Reading::Live(a) => now.particles.float(*a, i),
            Reading::Taken { first, values } => i.checked_sub(*first).and_then(|i| values.get(i)).copied().unwrap_or(0.0),
        }
    }
}

// z first, as the engine adds the squares up.
fn length([x, y, z]: Vec3) -> f32 {
    ((z * z + y * y) + x * x).sqrt()
}

/// Speeds divide by the step, or by 0.1 s when there is none.
fn per_second(dt: f32) -> f32 {
    1.0 / if dt == 0.0 { 0.1 } else { dt }
}

impl Source {
    fn at(&self, now: &Now<'_>, i: usize, span: &Span) -> f32 {
        let (points, time) = (now.points, now.time);
        match self {
            Source::Age => time.current,
            Source::EndcapAge => time.endcap_age(),
            // `5CBC5`: a fourth is outside the copy the engine makes.
            Source::PointComponent { point, component } => points.get(*point).position.get(*component).copied().unwrap_or(0.0),
            Source::PointChangeAge(point) => time.current - points.changed(*point),
            Source::PointSpeed(point) => length(points.moved(*point)) * per_second(time.dt),
            Source::Noise(n) => n.particle(now, i),
            Source::Particle(p) => p.at(now, i, span),
        }
    }
}

impl OfParticle {
    fn at(self, now: &Now<'_>, i: usize, span: &Span) -> f32 {
        let (particles, time) = (now.particles, now.time);
        // Files and maps have degrees, particles radians.
        let number = |a: Option<Attribute>, get: &dyn Fn(Attribute) -> Cell| {
            a.map_or(0.0, |a| match get(a) {
                Cell::Float(v) if a.is_angle() => v * 57.295776,
                Cell::Float(v) => v,
                Cell::Vector([x, ..]) => x,
                Cell::Int(v) => v as f32,
                Cell::Bones(_) => 0.0,
            })
        };
        let position = |a| particles.vector(a, i);
        let age = || time.current - particles.float(Attribute::CREATION_TIME, i);
        match self {
            OfParticle::PointDistance(point) => length(sub(position(Attribute::POSITION), now.points.get(point).position)),
            OfParticle::Age => age(),
            OfParticle::AgeNormalized => match particles.float(Attribute::LIFETIME, i) {
                life if life > 0.0 => age() / life,
                _ => 0.0,
            },
            OfParticle::Float(a) => number(a, &|a| particles.get(a, i)),
            OfParticle::InitialFloat(a) => number(a, &|a| particles.initial(a, i)),
            OfParticle::Component { attribute, component } => attribute.map_or(0.0, |a| position(a)[component]),
            OfParticle::Speed => length(sub(position(Attribute::POSITION), position(Attribute::PREVIOUS_POSITION))) * per_second(time.dt),
            // Both ways it counts from the first particle read.
            OfParticle::Number { reverse: true, .. } => particles.len() as f32 - i.saturating_sub(span.first) as f32,
            OfParticle::Number { initializing: true, .. } => span.number.wrapping_add(i.saturating_sub(span.first) as i32) as f32,
            OfParticle::Number { .. } => i as f32,
            OfParticle::NumberNormalized { below_one } => i as f32 * (1.0 / (particles.len() - usize::from(!below_one && !particles.is_empty())).max(1) as f32),
            OfParticle::RopeSegment { reverse } => {
                let [place, _, last] = position(Attribute::ROPE_SEGMENT);
                if reverse {
                    last - place
                } else {
                    place
                }
            }
            OfParticle::RopeSegmentNormalized => position(Attribute::ROPE_SEGMENT)[1],
        }
    }
}

/// A draw between two numbers; the engine ignores the input's map (`908E0`).
#[derive(Debug, Clone, PartialEq)]
struct Draw {
    between: Between,
    bias: Option<Bias>,
    sign_flip: bool,
    mode: Mode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// One value for the life of a particle, from its id and the integer the system drew for this input.
    Constant { slot: usize },
    /// A new value at every evaluation, shared by four neighbours.
    Varying,
}

impl Draw {
    fn value(range: [f64; 2], bias: Option<Bias>, sign_flip: bool, mode: &EnumValue, setup: &mut Setup) -> Result<FloatValue, String> {
        let mode = match mode.value {
            0 => {
                setup.slot += 1;
                Mode::Constant { slot: setup.slot - 1 }
            }
            1 => Mode::Varying,
            v => return Err(format!(" in mode {v}")),
        };
        setup.reads |= Attribute::ID.set();
        Ok(FloatValue { kind: Kind::Random(Draw { between: Between::new(range), bias, sign_flip, mode }) })
    }

    /// What one varying draw moves the query counter by.
    fn queries(&self) -> usize {
        1 + usize::from(self.sign_flip)
    }

    fn collection(&self, random: &mut Random) -> f32 {
        match self.mode {
            Mode::Constant { .. } => self.constant(random, 0),
            Mode::Varying => {
                let query = random.reserve(self.queries());
                self.varying(random, query)
            }
        }
    }

    fn constant(&self, random: &Random, id: i32) -> f32 {
        let Mode::Constant { slot } = self.mode else { return 0.0 };
        let i = id.wrapping_add(random.salt()).wrapping_add(random.slot(slot)).wrapping_add(random.seed());
        self.map(random.at(i), self.sign_flip && random.at(i.wrapping_add(37)) < 0.5)
    }

    fn varying(&self, random: &Random, query: i32) -> f32 {
        self.map(random.drawn(query), self.sign_flip && random.drawn(query.wrapping_add(1)) < 0.5)
    }

    fn map(&self, r: f32, flip: bool) -> f32 {
        let v = self.between.at(self.bias.map_or(r, |b| b.apply(r.min(1.0))));
        if flip {
            0.0 - v
        } else {
            v
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::still::Still;
    use super::*;
    use crate::attribute::AttributeSet;
    use crate::point::ControlPoint;
    use crate::step::Time;
    use s2_particle::typed::FloatMap;
    use s2_particle::List;
    use std::ops::Range;

    fn uniform(min: f32, max: f32, sign_flip: bool, mode: Mode) -> FloatValue {
        FloatValue { kind: Kind::Random(Draw { between: Between(min, max), bias: None, sign_flip, mode }) }
    }

    fn over<'v>(v: &'v FloatValue, s: &mut Still, range: Range<usize>) -> FloatReader<'v> {
        s.span = Span { first: range.start, end: range.end, ..s.span };
        v.reader(s)
    }

    #[test]
    fn constant_draws_by_id_seed_salt_and_slot() {
        let mut s = Still::new(2);
        s.random.draw_slots(1);
        s.random.salt = 17;
        let slot = (s.random.at(7) * -2_147_483_648.0) as i32;
        let v = uniform(2.0, 6.0, false, Mode::Constant { slot: 0 });
        s.particles.set(Attribute::ID, 0, Cell::Int(5));
        s.particles.set(Attribute::ID, 1, Cell::Int(900));
        let reader = v.reader(&mut s);
        for (i, id) in [5, 900].into_iter().enumerate() {
            let expected = s.random.at(slot.wrapping_add(id + 17 + 7)) * 4.0 + 2.0;
            assert_eq!([reader.at(&s, i), reader.at(&s, i)], [expected; 2]);
        }
        assert_eq!(v.collection(&mut s), s.random.at(slot.wrapping_add(24)) * 4.0 + 2.0);
        assert_eq!(s.random.queries(), 1);
    }

    // 5AE40
    #[test]
    fn varying_draws_once_for_four_neighbours_all_at_set_up() {
        let mut s = Still::new(10);
        let [a, b] = [uniform(0.0, 1.0, false, Mode::Varying), uniform(0.0, 1.0, true, Mode::Varying)];
        let (first, second) = (over(&a, &mut s, 2..10), over(&b, &mut s, 0..5));
        assert_eq!(s.random.queries(), 3 + 2 * 2);
        let r = |i: i32| s.random.at(7 + i);
        let got: Vec<f32> = (2..10).map(|i| first.at(&s, i)).collect();
        assert_eq!(got, [0, 0, 1, 1, 1, 1, 2, 2].map(r));
        let flipped = |i: i32| if r(i + 1) < 0.5 { 0.0 - r(i) } else { r(i) };
        assert_eq!([second.at(&s, 0), second.at(&s, 3), second.at(&s, 4)], [flipped(3), flipped(3), flipped(5)]);
        // A range that reaches past the last particle ends there.
        over(&a, &mut s, 9..usize::MAX);
        over(&a, &mut s, 10..20);
        assert_eq!(s.random.queries(), 8);
    }

    #[test]
    fn the_sign_flip_takes_the_entry_37_further_or_the_next_draw() {
        for k in 0..64 {
            let mut s = Still::new(0);
            s.random.slots_for_test(&[k]);
            let sign = |r: f32| if r < 0.5 { -1.0 } else { 1.0 };
            let v = uniform(1.0, 1.0, true, Mode::Constant { slot: 0 }).collection(&mut s);
            assert_eq!(v, sign(s.random.at(7 + k + 37)));
            s.random.reserve(k as usize);
            let v = uniform(1.0, 1.0, true, Mode::Varying).collection(&mut s);
            assert_eq!(v, sign(s.random.at(7 + k + 1)));
        }
    }

    #[test]
    fn a_reversed_range_stays_inside() {
        let mut s = Still::new(0);
        for _ in 0..200 {
            let v = uniform(5.0, -1.0, false, Mode::Varying).collection(&mut s);
            assert!((-1.0..=5.0).contains(&v));
        }
    }

    fn setup(list: List) -> Setup {
        Setup::new(list, 14, 0)
    }

    fn read(source: FloatSource) -> FloatValue {
        FloatValue::new(&FloatInput { source, map: FloatMap::Direct }, &mut setup(List::Operators)).unwrap()
    }

    /// The value for particle 0, and for the system.
    fn both(s: &mut Still, source: FloatSource) -> [f32; 2] {
        let v = read(source);
        let reader = v.reader(s);
        [reader.at(s, 0), v.collection(s)]
    }

    #[test]
    fn biased_draws_bend_the_random_number() {
        let mut s = Still::new(1);
        let bias = super::super::bias::stored(0, -0.5);
        let mode = EnumValue { value: 1, name: None };
        let v = read(FloatSource::RandomBiased { min: 10.0, max: 20.0, mode, seed: 0, sign_flip: false, bias });
        let r = s.random.at(7);
        assert_eq!(v.collection(&mut s), r / ((1.0 - r) * 2.0 + 1.0) * 10.0 + 10.0);
    }

    #[test]
    fn clocks_and_control_points() {
        let mut s = Still::new(1);
        s.time = Time { current: 3.0, dt: 0.5, ..Time::default() };
        assert_eq!(both(&mut s, FloatSource::CollectionAge), [3.0; 2]);
        assert_eq!(both(&mut s, FloatSource::EndcapAge), [0.0; 2]);
        (s.time.in_endcap, s.time.endcap_start) = (true, 2.25);
        assert_eq!(both(&mut s, FloatSource::EndcapAge), [0.75; 2]);
        // A stop that does not play the endcap leaves the start of a new system.
        s.time.endcap_start = Time::default().endcap_start;
        assert_eq!(both(&mut s, FloatSource::EndcapAge), [f32::MAX; 2]);
        s.points.set(2, ControlPoint::at([1.0, 2.0, 3.0]), 0.0);
        s.points.end_frame();
        s.points.set(2, ControlPoint::at([1.0, 5.0, 7.0]), 2.25);
        let component = |component| FloatSource::ControlPoint { control_point: 2, component };
        assert_eq!([0, 1, 2, -4, 3].map(|c| both(&mut s, component(c))), [[1.0; 2], [5.0; 2], [7.0; 2], [1.0; 2], [0.0; 2]]);
        assert_eq!(both(&mut s, FloatSource::ControlPointChangeAge { control_point: 2 }), [0.75; 2]);
        // Never set counts as set a second before the start.
        assert_eq!(both(&mut s, FloatSource::ControlPointChangeAge { control_point: 5 }), [4.0; 2]);
        // It moved by 3 and 4.
        assert_eq!(both(&mut s, FloatSource::ControlPointSpeed { control_point: 2 }), [10.0; 2]);
        s.particles.set(Attribute::POSITION, 0, Cell::Vector([1.0, 5.0, 19.0]));
        // Only a particle has a distance (`59880`).
        assert_eq!(both(&mut s, FloatSource::ControlPointDistance { control_point: 2 }), [12.0, 0.0]);
        s.time.dt = 0.0;
        assert_eq!(both(&mut s, FloatSource::ControlPointSpeed { control_point: 2 }), [50.0; 2]);
    }

    #[test]
    fn what_a_particle_has_is_0_for_the_system() {
        let mut s = Still::new(1);
        s.time = Time { current: 3.0, dt: 0.25, ..Time::default() };
        s.particles.set_float(Attribute::CREATION_TIME, 0, 1.0);
        s.particles.set_float(Attribute::LIFETIME, 0, 1.6);
        assert_eq!(both(&mut s, FloatSource::ParticleAge), [2.0, 0.0]);
        // Past its life it goes on past 1.
        assert_eq!(both(&mut s, FloatSource::ParticleAgeNormalized), [1.25, 0.0]);
        s.particles.set_float(Attribute::LIFETIME, 0, 0.0);
        assert_eq!(both(&mut s, FloatSource::ParticleAgeNormalized), [0.0; 2]);
        s.particles.set_float(Attribute::RADIUS, 0, 6.5);
        s.particles.set_float(Attribute::ROTATION, 0, 2.0);
        s.particles.set(Attribute::ID, 0, Cell::Int(12));
        assert_eq!([3, 4, 11].map(|attribute| both(&mut s, FloatSource::ParticleFloat { attribute })), [[6.5, 0.0], [114.59155, 0.0], [12.0, 0.0]]);
        s.particles.set_vector(Attribute::POSITION, 0, [3.0, 0.0, 4.0]);
        assert_eq!(both(&mut s, FloatSource::ParticleSpeed), [20.0, 0.0]);
        assert_eq!(both(&mut s, FloatSource::ParticleVectorComponent { attribute: 0, component: 2 }), [4.0, 0.0]);
        assert_eq!(both(&mut s, FloatSource::ParticleFloat { attribute: 77 }), [0.0; 2]);
    }

    #[test]
    fn what_a_particle_was_created_with() {
        let mut s = Still::new(1);
        s.particles.set_float(Attribute::RADIUS, 0, 5.0);
        s.particles.keep_initial(0..1);
        s.particles.set_float(Attribute::RADIUS, 0, 8.0);
        let source = FloatSource::ParticleInitialFloat { attribute: 3 };
        assert_eq!(both(&mut s, source.clone()), [5.0, 0.0]);
        // An initializer reads the particle as it is.
        let mut initializer = setup(List::Initializers);
        let v = FloatValue::new(&FloatInput { source: source.clone(), map: FloatMap::Direct }, &mut initializer).unwrap();
        let reader = v.reader(&mut s);
        assert_eq!(reader.at(&s, 0), 8.0);
        assert_eq!((initializer.reads, initializer.initial), (AttributeSet::EMPTY, AttributeSet::EMPTY));
        let mut operator = setup(List::Operators);
        FloatValue::new(&FloatInput { source, map: FloatMap::Direct }, &mut operator).unwrap();
        assert_eq!((operator.reads, operator.initial), (AttributeSet::EMPTY, Attribute::RADIUS.set()));
    }

    #[test]
    fn numbers_count_on_from_those_emitted_before() {
        let mut s = Still::new(10);
        let numbers = |s: &mut Still, list, reverse, first: usize| {
            let input = FloatInput { source: FloatSource::ParticleNumber { reverse }, map: FloatMap::Direct };
            let v = FloatValue::new(&input, &mut setup(list)).unwrap();
            let reader = over(&v, s, first..10);
            [first, 9].map(|i| reader.at(s, i))
        };
        assert_eq!(numbers(&mut s, List::Operators, false, 0), [0.0, 9.0]);
        assert_eq!(numbers(&mut s, List::Operators, true, 0), [10.0, 1.0]);
        // An initializer counts on from the number of its call's first particle, wherever in a group of four that is.
        s.span.number = 100;
        assert_eq!(numbers(&mut s, List::Initializers, false, 8), [100.0, 101.0]);
        assert_eq!(numbers(&mut s, List::Initializers, true, 8), [10.0, 9.0]);
        assert_eq!(numbers(&mut s, List::Initializers, false, 7), [100.0, 102.0]);
        assert_eq!(numbers(&mut s, List::Initializers, true, 7), [10.0, 8.0]);
    }

    // 5AE40
    #[test]
    fn only_a_plain_attribute_is_read_when_asked() {
        let mut s = Still::new(2);
        s.particles.set_float(Attribute::RADIUS, 0, 3.0);
        s.particles.set_float(Attribute::ROTATION, 0, 0.0);
        let float = |a: Attribute, map| {
            let input = FloatInput { source: FloatSource::ParticleFloat { attribute: a.index() as i64 }, map };
            FloatValue::new(&input, &mut setup(List::Operators)).unwrap()
        };
        let values = [
            float(Attribute::RADIUS, FloatMap::Direct),
            float(Attribute::RADIUS, FloatMap::Mult { factor: 10.0 }),
            float(Attribute::ROTATION, FloatMap::Direct),
        ];
        let readers = values.each_ref().map(|v| v.reader(&mut s));
        s.particles.set_float(Attribute::RADIUS, 0, 4.0);
        s.particles.set_float(Attribute::ROTATION, 0, 1.0);
        assert_eq!(readers.each_ref().map(|r| r.at(&s, 0)), [4.0, 30.0, 0.0]);
    }

    #[test]
    fn a_reader_from_zero_reads_the_oldest_particles() {
        let mut s = Still::new(10);
        (0..10).for_each(|i| s.particles.set_float(Attribute::RADIUS, i, i as f32));
        s.span = Span { first: 6, end: 8, number: 100, ..Span::default() };
        let read_at = |s: &mut Still, v: &FloatValue| {
            let reader = v.reader_from_zero(s);
            [6, 7].map(|i| reader.at(s, i))
        };
        let input = |source| FloatInput { source, map: FloatMap::Mult { factor: 1.0 } };
        let radius = FloatValue::new(&input(FloatSource::ParticleFloat { attribute: 3 }), &mut setup(List::Initializers)).unwrap();
        let number = FloatValue::new(&input(FloatSource::ParticleNumber { reverse: false }), &mut setup(List::Initializers)).unwrap();
        assert_eq!(read_at(&mut s, &radius), [0.0, 1.0]);
        assert_eq!(read_at(&mut s, &number), [100.0, 101.0]);
        // Two particles are one block of four, though 6 and 7 lie in the second.
        uniform(0.0, 1.0, false, Mode::Varying).reader_from_zero(&mut s);
        assert_eq!(s.random.queries(), 1);
    }

    #[test]
    fn normalized_numbers_reach_1_from_version_12_on() {
        let last = |version, count| {
            let mut s = Still::new(count);
            let input = FloatInput { source: FloatSource::ParticleNumberNormalized, map: FloatMap::Direct };
            let v = FloatValue::new(&input, &mut Setup::new(List::Operators, version, 0)).unwrap();
            let reader = v.reader(&mut s);
            reader.at(&s, count - 1)
        };
        assert_eq!([last(12, 5), last(11, 5), last(12, 1), last(11, 1)], [1.0, 0.8, 0.0, 0.0]);
    }

    #[test]
    fn maps_follow_the_source_but_not_a_number_or_a_draw() {
        let mut s = Still::new(1);
        s.time.current = 2.0;
        let times = |source| FloatInput { source, map: FloatMap::Mult { factor: 10.0 } };
        let mut at = |source| FloatValue::new(&times(source), &mut setup(List::Operators)).unwrap().collection(&mut s);
        assert_eq!([at(FloatSource::CollectionAge), at(FloatSource::Literal(3.0))], [20.0, 3.0]);
        let mode = EnumValue { value: 1, name: None };
        assert_eq!(at(FloatSource::Random { min: 4.0, max: 4.0, mode, seed: 0, sign_flip: false }), 4.0);
        // What only a particle has is 0 whatever the map.
        let add = FloatMap::Remap { input: [0.0, 1.0], output: [5.0, 6.0], mode: EnumValue { value: 0, name: None } };
        let input = FloatInput { source: FloatSource::ParticleAge, map: add };
        assert_eq!(FloatValue::new(&input, &mut setup(List::Operators)).unwrap().collection(&mut s), 0.0);
    }

    #[test]
    fn only_a_number_and_a_clock_settle() {
        let remap = || FloatMap::Remap { input: [0.0, 2.0], output: [30.0, 0.0], mode: EnumValue { value: 0, name: None } };
        let settles = |source| FloatValue::new(&FloatInput { source, map: remap() }, &mut setup(List::Emitters)).unwrap().settles();
        assert_eq!([settles(FloatSource::Literal(8.0)), settles(FloatSource::CollectionAge)], [Some([0.0, 8.0]), Some([2.0, 0.0])]);
        let mode = EnumValue { value: 1, name: None };
        assert_eq!(settles(FloatSource::Random { min: 4.0, max: 4.0, mode, seed: 0, sign_flip: false }), None);
        assert_eq!(settles(FloatSource::ControlPoint { control_point: 1, component: 0 }), None);
    }

    #[test]
    fn unknown_kinds_are_named() {
        let other = |source, map| FloatValue::new(&FloatInput { source, map }, &mut setup(List::Operators)).unwrap_err();
        let count = EnumValue::named("ParticleFloatType_t", "PF_TYPE_SNAPSHOT_COUNT").unwrap();
        let max = EnumValue::named("ParticleFloatMapType_t", "PF_MAP_TYPE_MAX").unwrap();
        assert_eq!(other(FloatSource::Other(count), FloatMap::Direct), "PF_TYPE_SNAPSHOT_COUNT");
        assert_eq!(other(FloatSource::ParticleAge, FloatMap::Other(max)), "PF_MAP_TYPE_MAX");
        let mut b = setup(List::Operators);
        FloatValue::new(&FloatInput { source: FloatSource::Invalid, map: FloatMap::Direct }, &mut b).unwrap();
        assert_eq!(b.unproven, ["PF_TYPE_INVALID counts as 0"]);
    }
}
