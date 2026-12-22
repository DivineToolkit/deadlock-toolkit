use s2_particle::typed::{EnumValue, FloatInput, FloatMap, FloatSource};

use super::bias::Bias;
use super::curve::Curve;
use super::kinds::map_name;
use crate::math::{finite, truncate};

/// What a float input does with the number its source gives.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Map {
    Direct,
    Times(f32),
    Remap { input: [f32; 2], output: Between, looped: bool, bias: Option<Bias> },
    Curve { curve: Curve, looped: bool },
    Notched { range: [f32; 2], outside: f32, inside: f32 },
    Round,
    Floor,
    Ceil,
    Rest(f32),
}

/// From one number to another, never past either.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Between(pub(super) f32, pub(super) f32);

impl Between {
    pub(super) fn new([a, b]: [f64; 2]) -> Between {
        Between(finite(a), finite(b))
    }

    pub(super) fn at(self, t: f32) -> f32 {
        let Between(a, b) = self;
        let v = t * (b - a) + a;
        if v.is_nan() {
            v
        } else {
            v.max(a.min(b)).min(a.max(b))
        }
    }
}

impl Map {
    pub(super) fn new(stored: &FloatMap) -> Result<Map, String> {
        let looped = |mode: &EnumValue| mode.value == 1;
        Ok(match stored {
            FloatMap::Direct => Map::Direct,
            FloatMap::Mult { factor } => Map::Times(finite(*factor)),
            FloatMap::Remap { input, output, mode } => Map::Remap { input: input.map(finite), output: Between::new(*output), looped: looped(mode), bias: None },
            FloatMap::RemapBiased { input, output, mode, bias } => {
                Map::Remap { input: input.map(finite), output: Between::new(*output), looped: looped(mode), bias: Some(Bias::new(bias)) }
            }
            FloatMap::Curve { curve, mode } => Map::Curve { curve: Curve::new(curve)?, looped: looped(mode) },
            FloatMap::Notched { range: [a, b], outside, inside } => {
                let (a, b) = (finite(*a), finite(*b));
                Map::Notched { range: [a.min(b), a.max(b)], outside: finite(*outside), inside: finite(*inside) }
            }
            FloatMap::Round { kind } => match kind.value {
                0 => Map::Round,
                1 => Map::Floor,
                2 => Map::Ceil,
                v => return Err(format!("{} of kind {v}", map_name(stored))),
            },
            FloatMap::Mod { divisor } => Map::Rest(finite(*divisor)),
            other => return Err(map_name(other).to_owned()),
        })
    }

    /// The input from which on the output stays the same, and that output (`38CF90`).
    pub(super) fn settles(&self) -> Option<[f32; 2]> {
        match self {
            Map::Remap { input, output, looped: false, .. } => Some([input[1], output.1]),
            Map::Curve { curve, looped: false } => Some([curve.length, curve.last()]),
            Map::Notched { range, outside, .. } => Some([range[1], *outside]),
            _ => None,
        }
    }

    /// What is no number goes through, as in the engine.
    pub(super) fn apply(&self, x: f32) -> f32 {
        let wrap = |looped: bool, length: f32| {
            if looped {
                let q = x / length;
                (q - q.floor()) * length
            } else {
                x
            }
        };
        match self {
            Map::Direct => x,
            Map::Times(f) => x * f,
            Map::Remap { input: [from, to], output, looped, bias } => {
                let x = wrap(*looped, *to);
                let span = to - from;
                let t = if span != 0.0 {
                    (x - from) / span
                } else if *from <= x {
                    1.0
                } else {
                    0.0
                };
                output.at(bias.map_or(t, |b| b.apply(t.min(1.0))))
            }
            Map::Curve { curve, looped } => curve.at(wrap(*looped, curve.length)),
            Map::Notched { range: [low, high], outside, inside } => {
                if *low <= x && x <= *high {
                    *inside
                } else {
                    *outside
                }
            }
            Map::Round => x.round_ties_even(),
            Map::Floor => x.floor(),
            Map::Ceil => x.ceil(),
            Map::Rest(c) => x - c * truncate(x / c) as f32,
        }
    }
}

/// What an `m_flOutputRemap` does with a result: the engine takes only the map of the input, never its source. A random
/// source stands for its range without a draw.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputRemap {
    map: Option<Map>,
}

impl Default for OutputRemap {
    fn default() -> Self {
        OutputRemap { map: Some(Map::Direct) }
    }
}

impl OutputRemap {
    pub(crate) fn new(input: &FloatInput) -> Result<OutputRemap, String> {
        let map = match (&input.source, &input.map) {
            (FloatSource::Random { min, max, .. } | FloatSource::RandomBiased { min, max, .. }, _) => {
                Some(Map::Remap { input: [0.0, 1.0], output: Between::new([*min, *max]), looped: false, bias: None })
            }
            // The invalid map type gives 0.
            (_, FloatMap::Other(e)) if e.value == -1 => None,
            (_, map) => Some(Map::new(map)?),
        };
        Ok(OutputRemap { map })
    }

    /// A multiplication.
    pub fn times(factor: f32) -> OutputRemap {
        OutputRemap { map: Some(Map::Times(factor)) }
    }

    pub fn apply(&self, x: f32) -> f32 {
        match &self.map {
            Some(map) => map.apply(x),
            None => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{bias, curve};
    use super::*;

    fn mode(value: i64) -> EnumValue {
        EnumValue { value, name: None }
    }

    fn mapped<const N: usize>(m: FloatMap, x: [f32; N]) -> [f32; N] {
        let m = Map::new(&m).unwrap();
        x.map(|x| m.apply(x))
    }

    #[test]
    fn direct_and_times() {
        assert_eq!(mapped(FloatMap::Direct, [-2.5, 1e30]), [-2.5, 1e30]);
        assert_eq!(mapped(FloatMap::Mult { factor: -3.0 }, [2.0, -0.5]), [-6.0, 1.5]);
        assert_eq!(mapped(FloatMap::Mult { factor: 1e30 }, [1e30, -1e30]), [f32::INFINITY, f32::NEG_INFINITY]);
    }

    #[test]
    fn remap_stops_at_both_ends_either_way_round() {
        let m = |output, looped| FloatMap::Remap { input: [2.0, 4.0], output, mode: mode(looped) };
        assert_eq!(mapped(m([10.0, 20.0], 0), [0.0, 2.0, 3.0, 4.0, 9.0]), [10.0, 10.0, 15.0, 20.0, 20.0]);
        assert_eq!(mapped(m([20.0, 10.0], 0), [0.0, 2.5, 9.0]), [20.0, 17.5, 10.0]);
        // Looped, 7 and -1 are 3 again: the length is the end of the input, not its span.
        assert_eq!(mapped(m([10.0, 20.0], 1), [7.0, -1.0, 4.0, 5.0]), [15.0, 15.0, 10.0, 10.0]);
        let step = FloatMap::Remap { input: [1.0; 2], output: [5.0, 6.0], mode: mode(0) };
        assert_eq!(mapped(step, [0.9, 1.0, 1.1]), [5.0, 6.0, 6.0]);
    }

    #[test]
    fn remap_with_a_bias() {
        let m = FloatMap::RemapBiased { input: [0.0, 2.0], output: [0.0, 100.0], mode: mode(0), bias: bias::stored(0, -0.5) };
        assert_eq!(mapped(m, [-1.0, 0.0, 0.5, 1.0, 1.5, 2.0, 5.0]), [0.0, 0.0, 10.0, 25.0, 50.0, 100.0, 100.0]);
    }

    #[test]
    fn curve_clamped_and_looped() {
        let m = |looped| FloatMap::Curve { curve: curve::stored(&[(0.0, 0.0), (2.0, 8.0)], "LINEAR", [2.0, 10.0]), mode: mode(looped) };
        assert_eq!(mapped(m(0), [0.5, 2.5, -0.5]), [2.0, 8.0, 0.0]);
        assert_eq!(mapped(m(1), [0.5, 2.5, -0.5]), [2.0, 2.0, 6.0]);
    }

    // 38CF90
    #[test]
    fn a_clamped_map_says_where_it_settles() {
        let settles = |m: FloatMap| Map::new(&m).unwrap().settles();
        let remap = |looped| FloatMap::Remap { input: [1.0, 3.0], output: [50.0, 5.0], mode: mode(looped) };
        assert_eq!([settles(remap(0)), settles(remap(1))], [Some([3.0, 5.0]), None]);
        let curve = |looped| FloatMap::Curve { curve: curve::stored(&[(0.0, 9.0), (2.0, 4.0)], "LINEAR", [2.5, 10.0]), mode: mode(looped) };
        assert_eq!([settles(curve(0)), settles(curve(1))], [Some([2.5, 4.0]), None]);
        assert_eq!(settles(FloatMap::Notched { range: [3.0, 1.0], outside: 7.0, inside: 9.0 }), Some([3.0, 7.0]));
        assert_eq!([settles(FloatMap::Direct), settles(FloatMap::Mult { factor: 0.0 }), settles(FloatMap::Mod { divisor: 2.0 })], [None; 3]);
    }

    #[test]
    fn notch_rounding_and_rest() {
        let notch = FloatMap::Notched { range: [3.0, 1.0], outside: 7.0, inside: 9.0 };
        assert_eq!(mapped(notch, [0.9, 1.0, 2.0, 3.0, 3.1]), [7.0, 9.0, 9.0, 9.0, 7.0]);
        let x = [0.5, 1.5, -0.5, 1.2, -1.2];
        let round = |kind| mapped(FloatMap::Round { kind: mode(kind) }, x);
        assert_eq!([round(0), round(1), round(2)], [[0.0, 2.0, 0.0, 1.0, -1.0], [0.0, 1.0, -1.0, 1.0, -2.0], [1.0, 2.0, 0.0, 2.0, -1.0]]);
        assert_eq!(mapped(FloatMap::Mod { divisor: 2.0 }, [5.0, -5.0, 1.5]), [1.0, -1.0, 1.5]);
    }

    #[test]
    fn what_is_no_number_goes_through() {
        assert_eq!(mapped(FloatMap::Mod { divisor: 0.0 }, [0.0]), [0.0]);
        let looped = FloatMap::Remap { input: [1.0, 0.0], output: [5.0, 6.0], mode: mode(1) };
        assert!(mapped(looped, [0.0, 1.0, f32::NAN]).iter().all(|v| v.is_nan()));
        let clamped = FloatMap::Remap { input: [0.0, 1.0], output: [5.0, 6.0], mode: mode(0) };
        let [none, high, low] = mapped(clamped, [f32::NAN, f32::INFINITY, f32::NEG_INFINITY]);
        assert!(none.is_nan() && [high, low] == [6.0, 5.0]);
        assert!(Map::new(&FloatMap::Round { kind: mode(7) }).is_err() && Map::new(&FloatMap::Other(mode(7))).is_err());
    }
}
