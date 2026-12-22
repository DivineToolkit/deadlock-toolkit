use s2_particle::typed::Noise as Stored;

use super::scope::Now;
use crate::attribute::{Attribute, AttributeKind, AttributeSet};
use crate::math::{add, finite, saturate, scale, truncate, Vec3};
use crate::noise::{cells, curl, gradient, sine, value};
use crate::point::POINTS;
use crate::tables::Tables;

/// Noise at the particle's place that may drift with time (`8F950`).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Noise {
    /// The vector attribute that is the place.
    pub(super) place: Option<Attribute>,
    /// The control point that is the place for the system as a whole.
    point: Option<usize>,
    output: [f32; 2],
    scale: f32,
    rate: Vec3,
    offset: f32,
    octaves: u8,
    basis: Basis,
    /// How far cell noise strays, from the offset.
    jitter: f32,
    layer: Layer,
    layer_scale: f32,
    mix: f32,
    shape: Shape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Basis {
    Value,
    Gradient,
    Cells,
    Curl,
    Nothing,
}

impl Basis {
    /// `jitter` and `seed` are for cells only.
    fn at(self, tables: &Tables, p: Vec3, jitter: f32, seed: f32) -> f32 {
        match self {
            Basis::Value => value(p),
            Basis::Gradient => gradient(p),
            Basis::Cells => cells(p, jitter, seed),
            Basis::Curl => curl(tables, p)[0],
            Basis::Nothing => 0.0,
        }
    }
}

/// A second noise the first one moves, mixed in (`81930`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    None,
    Highlight,
    Feedback,
    Loopy,
    Contrast,
    Alternate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Plain,
    Lines,
    Clumps,
    Rings,
    One,
}

impl Noise {
    pub(super) fn new(stored: &Stored) -> Noise {
        let offset = finite(stored.offset);
        let basis = match stored.noise_type.value {
            1 => Basis::Gradient,
            2 => Basis::Cells,
            3 => Basis::Curl,
            4 => Basis::Nothing,
            _ => Basis::Value,
        };
        Noise {
            place: Attribute::new(stored.position_attribute).filter(|a| a.kind() == AttributeKind::Vector),
            point: usize::try_from(stored.control_point).ok().map(|i| i.min(POINTS - 1)),
            output: stored.output.map(finite),
            scale: finite(stored.scale) * 0.1,
            rate: stored.offset_rate.map(finite),
            offset,
            octaves: if basis == Basis::Nothing { 1 } else { stored.octaves.clamp(1, 4) as u8 },
            basis,
            jitter: saturate(remainder(offset + 1.7234, f32::from_bits(0x3F25_F8B1))) * 0.199_999_99 + 0.75,
            layer: match stored.turbulence.value {
                1 => Layer::Highlight,
                2 => Layer::Feedback,
                3 => Layer::Loopy,
                4 => Layer::Contrast,
                5 => Layer::Alternate,
                _ => Layer::None,
            },
            layer_scale: finite(stored.turbulence_scale),
            mix: finite(stored.turbulence_mix),
            shape: match stored.modifier.value {
                0 => Shape::Plain,
                1 => Shape::Lines,
                2 => Shape::Clumps,
                3 => Shape::Rings,
                _ => Shape::One,
            },
        }
    }

    pub(super) fn reads(&self) -> AttributeSet {
        self.place.map_or(AttributeSet::EMPTY, Attribute::set)
    }

    pub(super) fn collection(&self, now: &Now<'_>) -> f32 {
        self.at(now, self.point.map_or([0.0; 3], |i| now.points.get(i).position))
    }

    pub(super) fn particle(&self, now: &Now<'_>, i: usize) -> f32 {
        self.at(now, self.place.map_or([0.0; 3], |a| now.particles.vector(a, i)))
    }

    fn at(&self, now: &Now<'_>, place: Vec3) -> f32 {
        let drift = self.rate.map(|r| now.time.current * r * 0.1 + self.offset);
        let v = self.sample(now.random.tables(), std::array::from_fn(|i| (place[i] + 1.0) * self.scale + drift[i]));
        let [low, high] = self.output;
        low + (high - low) * saturate(self.shape.of(v))
    }

    fn sample(&self, tables: &Tables, p: Vec3) -> f32 {
        let mut sum = 0.0;
        for octave in 0..self.octaves {
            sum += self.basis.at(tables, scale(p, f32::from(1_u8 << octave)), self.jitter, self.offset);
        }
        let base = sum / [1.0, 1.5, 1.75, 1.875][usize::from(self.octaves - 1)];
        let near = scale(p, self.layer_scale);
        let moved = |by: Vec3, amount: f32| add(scale(by, amount), near);
        let layer = match self.layer {
            Layer::None => return base,
            Layer::Highlight => 1.0 - self.basis.at(tables, add(near, [2.804, 1.98, 2.43]), 0.9, 132.0).abs() * 2.0,
            Layer::Feedback => self.basis.at(tables, moved([1.804, 2.98, 1.43], base), 0.9, 324.0),
            Layer::Loopy => {
                let whole = truncate(base.abs());
                let g = base.abs() - whole as f32;
                let wave = (-4.0 * g + 4.0) * g;
                let wave = if (whole & 1 == 1) == base.is_sign_negative() { wave } else { -wave };
                self.basis.at(tables, moved([1.244, -1.15, 2.37], wave), 0.9, 132.0)
            }
            Layer::Contrast => (2.0 * self.basis.at(tables, moved([2.93, 2.734, 2.13], 2.0 - base), 0.9, 132.0)).clamp(-1.0, 1.0),
            Layer::Alternate => {
                let other = if self.basis == Basis::Cells { Basis::Gradient } else { Basis::Cells };
                1.0 - (1.0 - base * other.at(tables, moved([3.393, 3.734, 3.313], base), 0.97, 22.0))
            }
        };
        layer * self.mix + (1.0 - self.mix) * base
    }
}

impl Shape {
    fn of(self, v: f32) -> f32 {
        match self {
            Shape::Plain => v * 0.5 + 0.5,
            Shape::Lines => {
                let s = sine(3.0 * std::f32::consts::PI * v);
                s * s
            }
            Shape::Clumps => [0.75, 1.5, 3.0, 6.0].iter().fold(-0.5, |sum, d| sum + v.abs() / d),
            Shape::Rings => (sine(std::f32::consts::PI * v).abs().min(1.0) + 0.25) / 1.25,
            Shape::One => 1.0,
        }
    }
}

/// What is left of `x` after the nearest multiple of `y`.
fn remainder(x: f32, y: f32) -> f32 {
    let (x, y) = (f64::from(x), f64::from(y));
    (x - (x / y).round_ties_even() * y) as f32
}

#[cfg(test)]
mod tests {
    use super::super::scope::Scope;
    use super::super::still::Still;
    use super::*;
    use crate::store::Cell;
    use s2_particle::typed::EnumValue;

    /// The game's plainest noise, with a change.
    fn stored(change: impl FnOnce(&mut Stored)) -> Stored {
        let mut n = Stored::new().unwrap();
        (n.position_attribute, n.control_point, n.output, n.scale, n.octaves) = (0, 3, [0.0, 1.0], 10.0, 1);
        (n.turbulence_scale, n.turbulence_mix) = (1.0, 0.5);
        change(&mut n);
        n
    }

    fn of(value: i64) -> EnumValue {
        EnumValue { value, name: None }
    }

    const PLACE: Vec3 = [0.25, 1.5, 2.75];

    /// The noise before its shape, at `PLACE` + 1.
    fn sample(stored: &Stored) -> f32 {
        Noise::new(stored).sample(&Tables::substitute(), [1.25, 2.5, 3.75])
    }

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-5, "{a} is not {b}");
    }

    #[test]
    fn the_place_is_scaled_and_drifts() {
        let mut s = Still::new(1);
        s.particles.set(Attribute::POSITION, 0, Cell::Vector(PLACE));
        let n = Noise::new(&stored(|_| ()));
        // The value at (1.25, 2.5, 3.75) is 0.350438; a scale of 10 counts as 1.
        close(n.particle(&s.now(), 0), 0.350438 * 0.5 + 0.5);
        close(Noise { output: [10.0, 20.0], ..n.clone() }.particle(&s.now(), 0), 16.75219);
        s.time.current = 5.0;
        s.particles.set(Attribute::POSITION, 0, Cell::Vector([-0.75, 0.5, 1.75]));
        let drifting = Noise::new(&stored(|n| {
            n.offset_rate = [1.0; 3];
            n.offset = 0.5;
        }));
        close(drifting.particle(&s.now(), 0), 0.350438 * 0.5 + 0.5);
        // The system as a whole is where the control point is.
        s.points.set(3, crate::ControlPoint::at(PLACE), 0.0);
        close(n.collection(&s.now()), 0.350438 * 0.5 + 0.5);
        let nowhere = Noise::new(&stored(|n| n.control_point = -1));
        assert_eq!(nowhere.collection(&s.now()), value([1.0; 3]) * 0.5 + 0.5);
    }

    #[test]
    fn bases() {
        close(sample(&stored(|n| n.noise_type = of(1))), -0.110_721_11);
        assert_eq!(sample(&stored(|n| n.noise_type = of(3))), curl(&Tables::substitute(), [1.25, 2.5, 3.75])[0]);
        assert_eq!(
            sample(&stored(|n| {
                n.noise_type = of(4);
                n.octaves = 4;
            })),
            0.0
        );
    }

    // 37938E
    #[test]
    fn how_far_cells_stray() {
        let jitter = |offset| Noise::new(&stored(|n| n.offset = offset)).jitter;
        // 101.7234 is 157 times 0.648326 less 0.0638, which counts as none.
        assert_eq!(jitter(100.0), 0.75);
        // 2.0234 is 3 times 0.648326 and 0.078422.
        close(jitter(0.3), 0.765_684_4);
        // 243.98162 is 376 times 0.648326 and 0.211052; a period of 0.6483 would leave 0.2208.
        close(jitter(242.258_22), 0.75 + 0.211_052 * 0.2);
    }

    #[test]
    fn octaves_add_up() {
        let at = |k: f32| value([1.25 * k, 2.5 * k, 3.75 * k]);
        assert_eq!(sample(&stored(|n| n.octaves = 2)), (at(1.0) + at(2.0)) / 1.5);
        let four = (at(1.0) + at(2.0) + at(4.0) + at(8.0)) / 1.875;
        assert_eq!(sample(&stored(|n| n.octaves = 3)), (at(1.0) + at(2.0) + at(4.0)) / 1.75);
        assert_eq!([4, 9].map(|octaves| sample(&stored(|n| n.octaves = octaves))), [four; 2]);
    }

    #[test]
    fn layers() {
        let base = value([1.25, 2.5, 3.75]);
        let layered = |kind: i64, layer_scale: f64| {
            sample(&stored(|n| {
                n.turbulence = of(kind);
                n.turbulence_scale = layer_scale;
            }))
        };
        // Mixed half and half; a layer scale of 0 leaves only what the first noise moves.
        close(layered(1, 1.0), (1.0 - value([4.054, 4.48, 6.18]).abs() * 2.0 + base) / 2.0);
        close(layered(2, 0.0), (value([1.804, 2.98, 1.43].map(|c| c * base)) + base) / 2.0);
        let wave = (4.0 - 4.0 * base) * base;
        close(layered(3, 0.0), (value([1.244, -1.15, 2.37].map(|c| c * wave)) + base) / 2.0);
        close(layered(4, 0.0), ((2.0 * value([2.93, 2.734, 2.13].map(|c| c * (2.0 - base)))).clamp(-1.0, 1.0) + base) / 2.0);
        close(layered(5, 0.0), (base * cells([3.393, 3.734, 3.313].map(|c| c * base), 0.97, 22.0) + base) / 2.0);
    }

    #[test]
    fn shapes() {
        let half = [Shape::Plain, Shape::Lines, Shape::Clumps, Shape::Rings, Shape::One].map(|s| s.of(0.5));
        // 0.5 / 0.75 + 0.5 / 1.5 + 0.5 / 3 + 0.5 / 6 - 0.5 = 0.75.
        for (got, want) in half.into_iter().zip([0.75, 1.0, 0.75, 1.0, 1.0]) {
            assert!((got - want).abs() < 1e-4, "{half:?}");
        }
        close(Shape::Rings.of(0.0), 0.2);
        close(Shape::Clumps.of(0.0), -0.5);
    }
}
