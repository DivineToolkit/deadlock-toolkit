use s2_particle::typed::Bias as Stored;

use crate::math::{finite, pow, saturate};

/// Bends a number between 0 and 1 (`5B660`, `6F270`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Bias {
    /// The same for every input.
    Constant(f32),
    Standard(f32),
    Gain(f32),
    Power(f32),
}

impl Bias {
    pub(super) fn new(stored: &Stored) -> Bias {
        let p = finite(stored.parameter);
        match stored.kind.value {
            kind @ (0 | 1) => match saturate((p + 1.0) * 0.5) {
                0.0 => Bias::Constant(0.0),
                1.0 => Bias::Constant(1.0),
                v if kind == 0 => Bias::Standard(1.0 / v - 2.0),
                v => Bias::Gain(1.0 / v - 2.0),
            },
            2 => {
                let k = if p >= 0.0 { 1.0 - saturate(p) } else { 20.0 - saturate(p + 1.0) * 19.0 };
                if k > 0.0 {
                    Bias::Power(k.min(20.0))
                } else {
                    Bias::Constant(1.0)
                }
            }
            _ => Bias::Constant(0.0),
        }
    }

    pub(super) fn apply(self, t: f32) -> f32 {
        let bend = |t: f32, k: f32| t / ((1.0 - t) * k + 1.0);
        match self {
            Bias::Constant(v) => v,
            Bias::Standard(k) => bend(t, k),
            Bias::Gain(k) if t < 0.5 => bend(t + t, k) * 0.5,
            Bias::Gain(k) => 1.0 - bend(2.0 - (t + t), k) * 0.5,
            Bias::Power(_) if t <= 0.0 => 0.0,
            Bias::Power(_) if t >= 1.0 => 1.0,
            Bias::Power(k) => pow(t, k),
        }
    }
}

#[cfg(test)]
pub(super) fn stored(kind: i64, parameter: f64) -> Stored {
    Stored::new(s2_particle::typed::EnumValue { value: kind, name: None }, parameter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bent(kind: i64, parameter: f64) -> [f32; 5] {
        [0.0, 0.25, 0.5, 0.75, 1.0].map(|t| Bias::new(&stored(kind, parameter)).apply(t))
    }

    #[test]
    fn standard() {
        assert_eq!(bent(0, 0.0), [0.0, 0.25, 0.5, 0.75, 1.0]);
        // v = 0.25, k = 2: t / (3 - 2t).
        assert_eq!(bent(0, -0.5), [0.0, 0.1, 0.25, 0.5, 1.0]);
        assert_eq!([bent(0, -1.0), bent(0, 1.5)], [[0.0; 5], [1.0; 5]]);
    }

    #[test]
    fn gain() {
        // Each half is the standard bend: 0.5 / (0.5 * 2 + 1) * 0.5.
        assert_eq!(bent(1, -0.5), [0.0, 0.125, 0.5, 0.875, 1.0]);
    }

    #[test]
    fn exponential_and_unknown() {
        let near = |got: f32, want: f32| assert!((got - want).abs() < 3e-4, "{got} is not {want}");
        for (got, want) in bent(2, 0.5).into_iter().zip([0.0, 0.5, 0.5_f32.sqrt(), 0.75_f32.sqrt(), 1.0]) {
            near(got, want);
        }
        // k = 20 - 0.95 * 19 = 1.95.
        near(bent(2, -0.05)[1], 0.25_f32.powf(1.95));
        assert_ne!(bent(2, -0.05)[1], 0.25_f32.powf(1.95));
        assert_eq!([bent(2, 1.0), bent(9, 0.3)], [[1.0; 5], [0.0; 5]]);
    }
}
