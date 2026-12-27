use s2_particle::typed;

use crate::math::finite;

/// A curve through keys, as cubic pieces with the slopes the engine gives them on load (`378F10`).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Curve {
    keys: Vec<Key>,
    low: f32,
    high: f32,
    /// Where a looped input starts over.
    pub(super) length: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Key {
    x: f32,
    y: f32,
    slope_in: f32,
    slope_out: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tangent {
    Linear,
    Spline,
    Free,
    Mirror,
    Sine,
    Flat,
}

impl Tangent {
    fn new(name: &str) -> Result<Tangent, String> {
        Ok(match name {
            "CURVE_TANGENT_LINEAR" => Tangent::Linear,
            "CURVE_TANGENT_SPLINE" => Tangent::Spline,
            "CURVE_TANGENT_FREE" => Tangent::Free,
            "CURVE_TANGENT_MIRROR" => Tangent::Mirror,
            "CURVE_TANGENT_SINE" => Tangent::Sine,
            "CURVE_TANGENT_FLAT" => Tangent::Flat,
            _ => return Err(format!("curve tangent {name:?}")),
        })
    }
}

const RISE: f32 = 1.60305;
const LEVEL: f32 = 0.041_337_7;

impl Curve {
    pub(super) fn new(stored: &typed::Curve) -> Result<Curve, String> {
        let tangents: Vec<(Tangent, Tangent)> = stored.tangents.iter().map(|(a, b)| Ok((Tangent::new(a)?, Tangent::new(b)?))).collect::<Result<_, String>>()?;
        let mut keys: Vec<Key> = stored
            .keys
            .iter()
            .zip(&tangents)
            .map(|(k, _)| Key { x: finite(k.x), y: finite(k.y), slope_in: finite(k.slope_in), slope_out: finite(k.slope_out) })
            .collect();
        for i in 1..keys.len() {
            keys[i].x = keys[i].x.max(keys[i - 1].x + 0.0001);
        }
        let slope = |a: &Key, b: &Key| (b.y - a.y) / (b.x - a.x);
        let slopes: Vec<(f32, f32)> = (0..keys.len())
            .map(|i| {
                let (key, before, after) = (keys[i], i.checked_sub(1).and_then(|i| keys.get(i)), keys.get(i + 1));
                let (last, next) = (before.map_or(0.0, |b| slope(b, &key)), after.map_or(0.0, |a| slope(&key, a)));
                let spline = match (before, after) {
                    (Some(b), Some(a)) => slope(b, a),
                    (None, _) => next,
                    _ => last,
                };
                let part = |other: Option<&Key>, sign: f32| {
                    let (dx, dy) = other.map_or((0.0, 0.0), |o| ((o.x - key.x) * sign, (o.y - key.y) * sign));
                    (if dx == 0.0 { 1.0 } else { 1.0 / dx }, dy)
                };
                let (mode_in, mode_out) = tangents[i];
                let slope_in = match mode_in {
                    Tangent::Linear => last,
                    Tangent::Spline => spline,
                    Tangent::Free => key.slope_in,
                    Tangent::Mirror | Tangent::Flat => 0.0,
                    Tangent::Sine => {
                        let (per, dy) = part(before, -1.0);
                        (if dy <= 0.0 { -RISE } else { -LEVEL }) * per
                    }
                };
                let slope_out = match mode_out {
                    Tangent::Linear => next,
                    Tangent::Spline => spline,
                    Tangent::Free => key.slope_out,
                    Tangent::Mirror => slope_in,
                    Tangent::Flat => 0.0,
                    Tangent::Sine => {
                        let (per, dy) = part(after, 1.0);
                        (if dy <= 0.0 { LEVEL } else { RISE }) * per
                    }
                };
                (if mode_in == Tangent::Mirror { slope_out } else { slope_in }, slope_out)
            })
            .collect();
        for (k, (slope_in, slope_out)) in keys.iter_mut().zip(slopes) {
            (k.slope_in, k.slope_out) = (slope_in, slope_out);
        }
        Ok(Curve { keys, low: finite(stored.domain_min[1]), high: finite(stored.domain_max[1]), length: finite(stored.domain_max[0]) })
    }

    /// The last key's value.
    pub(super) fn last(&self) -> f32 {
        self.keys.last().map_or(0.0, |k| k.y)
    }

    /// The same as the client runs it: with fewer than two keys it is `x` itself, in the domain (client `1822F45F0`).
    pub(super) fn at_in_client(&self, x: f32) -> f32 {
        if self.keys.len() < 2 {
            x.max(self.low).min(self.high)
        } else {
            self.at(x)
        }
    }

    /// The value at `x` (`6F410`); a curve needs two keys to be one.
    pub(super) fn at(&self, x: f32) -> f32 {
        // The first key at or past `x`, but never the first of all; the last when there is none.
        let right = self.keys.partition_point(|k| k.x < x || x.is_nan()).clamp(1, self.keys.len().max(2) - 1);
        let (Some(a), Some(b)) = (right.checked_sub(1).and_then(|i| self.keys.get(i)), self.keys.get(right)) else { return 0.0 };
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let t = if dx == 0.0 { x - a.x } else { (x - a.x) / dx };
        let t = if t >= 0.0 { t.min(1.0) } else { 0.0 };
        let (m0, m1) = (a.slope_out, b.slope_in);
        let y = ((((m0 + m1) * dx - (dy + dy)) * t + (-m1 - (m0 + m0)) * dx + dy * 3.0) * t + m0 * dx) * t + a.y;
        y.max(self.low).min(self.high)
    }
}

#[cfg(test)]
pub(super) fn stored(keys: &[(f64, f64)], tangent: &str, domain_max: [f64; 2]) -> typed::Curve {
    let name = format!("CURVE_TANGENT_{tangent}");
    typed::Curve {
        keys: keys.iter().map(|&(x, y)| typed::CurveKey { x, y, slope_in: 0.5, slope_out: 3.0 }).collect(),
        tangents: vec![(name.clone(), name); keys.len()],
        domain_min: [0.0, -10.0],
        domain_max,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(keys: &[(f64, f64)], tangent: &str) -> Curve {
        Curve::new(&stored(keys, tangent, [1.0, 10.0])).unwrap()
    }

    fn slopes(c: &Curve) -> Vec<(f32, f32)> {
        c.keys.iter().map(|k| (k.slope_in, k.slope_out)).collect()
    }

    const HILL: [(f64, f64); 3] = [(0.0, 0.0), (0.5, 4.0), (1.0, 2.0)];

    #[test]
    fn linear_pieces() {
        let c = curve(&HILL, "LINEAR");
        assert_eq!(slopes(&c), [(0.0, 8.0), (8.0, -4.0), (-4.0, 0.0)]);
        assert_eq!([-3.0, 0.0, 0.25, 0.5, 0.75, 1.0, 9.0].map(|x| c.at(x)), [0.0, 0.0, 2.0, 4.0, 3.0, 2.0, 2.0]);
        assert_eq!(c.at(f32::NAN), 4.0);
    }

    #[test]
    fn spline_pieces() {
        let c = curve(&HILL, "SPLINE");
        assert_eq!(slopes(&c), [(8.0, 8.0), (2.0, 2.0), (-4.0, -4.0)]);
        // The middle of a piece is (y0 + y1) / 2 + (m0 - m1) * dx / 8.
        assert_eq!([c.at(0.25), c.at(0.75)], [2.0 + 6.0 / 16.0, 3.0 + 6.0 / 16.0]);
    }

    #[test]
    fn stored_mirrored_flat_and_sine_slopes() {
        assert_eq!(slopes(&curve(&HILL, "FREE")), [(0.5, 3.0); 3]);
        assert_eq!(slopes(&curve(&HILL, "FLAT")), [(0.0, 0.0); 3]);
        assert_eq!(slopes(&curve(&HILL, "MIRROR")), [(0.0, 0.0); 3]);
        assert_eq!(slopes(&curve(&HILL, "SINE")), [(-RISE, RISE * 2.0), (-LEVEL * 2.0, LEVEL * 2.0), (-RISE * 2.0, LEVEL)]);
        let mut mixed = stored(&HILL, "FREE", [1.0, 10.0]);
        mixed.tangents[0].0 = "CURVE_TANGENT_MIRROR".to_owned();
        mixed.tangents[1].1 = "CURVE_TANGENT_MIRROR".to_owned();
        assert_eq!(slopes(&Curve::new(&mixed).unwrap()), [(3.0, 3.0), (0.5, 0.5), (0.5, 3.0)]);
        mixed.tangents[2].0 = "CURVE_TANGENT_ODD".to_owned();
        assert_eq!(Curve::new(&mixed).unwrap_err(), "curve tangent \"CURVE_TANGENT_ODD\"");
    }

    #[test]
    fn keys_move_apart_and_values_stay_in_the_domain() {
        let c = curve(&[(0.5, 0.0), (0.5, 12.0), (0.2, -30.0)], "LINEAR");
        assert_eq!(c.keys.iter().map(|k| k.x).collect::<Vec<_>>(), [0.5, 0.5 + 0.0001, 0.5 + 0.0001 + 0.0001]);
        assert_eq!([c.at(0.0), c.at(0.500_1), c.at(1.0)], [0.0, 10.0, -10.0]);
    }

    #[test]
    fn fewer_than_two_keys_are_zero() {
        assert_eq!([curve(&[], "FLAT").at(0.5), curve(&[(0.0, 7.0)], "FLAT").at(0.5)], [0.0; 2]);
        let mut short = stored(&HILL, "LINEAR", [1.0, 10.0]);
        short.tangents.truncate(1);
        assert_eq!(Curve::new(&short).unwrap().at(0.5), 0.0);
    }
}
