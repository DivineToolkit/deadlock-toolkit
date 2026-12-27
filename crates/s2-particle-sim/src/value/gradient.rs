use s2_particle::typed;

use crate::math::{finite, Vec3};

/// Colours along a line, blended in the bytes they are stored as (`37A2E0`).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Gradient {
    stops: Vec<(f32, [u8; 3])>,
}

/// A stored colour as 0 to 1.
pub(super) fn color(rgb: [u8; 3]) -> Vec3 {
    rgb.map(|c| f32::from(c) * (1.0 / 255.0))
}

/// The row of 64 texels the engine makes of a gradient that stands for a texture (`37A0B0`): the last is at 63/64.
pub(crate) fn texels(stored: &typed::Gradient) -> [[u8; 4]; 64] {
    let gradient = Gradient::new(stored);
    std::array::from_fn(|i| {
        let [r, g, b] = gradient.bytes(i as f32 / 64.0);
        [r, g, b, 255]
    })
}

impl Gradient {
    pub(super) fn new(stored: &typed::Gradient) -> Gradient {
        Gradient { stops: stored.stops.iter().map(|s| (finite(s.position), s.color.rgb)).collect() }
    }

    pub(super) fn at(&self, t: f32) -> Vec3 {
        color(self.bytes(t))
    }

    pub(super) fn bytes(&self, t: f32) -> [u8; 3] {
        let (Some(first), Some(last)) = (self.stops.first(), self.stops.last()) else { return [255; 3] };
        let Some(left) = self.search(t) else { return first.1 };
        let (Some(&(p0, c0)), Some(&(p1, c1))) = (self.stops.get(left), self.stops.get(left + 1)) else { return last.1 };
        if p1 - p0 < 1e-5 {
            return c0;
        }
        let u = (t - p0) / (p1 - p0);
        std::array::from_fn(|i| {
            let (a, b) = (f32::from(c0[i]), f32::from(c1[i]));
            ((b - a) * u + a) as u8
        })
    }

    /// The engine's own search: with unsorted stops the outcome depends on its steps.
    fn search(&self, t: f32) -> Option<usize> {
        let (mut low, mut high) = (0, self.stops.len());
        while low < high {
            let middle = (low + high - 1) >> 1;
            let p = self.stops.get(middle)?.0;
            if t <= p && p <= t {
                return Some(middle);
            }
            if t <= p {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        high.checked_sub(1)
    }
}

#[cfg(test)]
pub(super) fn stored(stops: &[(f64, [u8; 3])]) -> typed::Gradient {
    typed::Gradient { stops: stops.iter().map(|&(position, [r, g, b])| typed::GradientStop { position, color: typed::Color::rgb(r, g, b) }).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(stops: &[(f64, [u8; 3])], t: f32) -> [u8; 3] {
        Gradient::new(&stored(stops)).bytes(t)
    }

    #[test]
    fn blends_bytes_and_cuts_the_fraction() {
        let g = [(0.0, [0, 255, 10]), (0.5, [255, 0, 10]), (1.0, [100, 200, 10])];
        // 255 * 0.5 = 127.5.
        assert_eq!(bytes(&g, 0.25), [127, 127, 10]);
        assert_eq!(bytes(&g, 0.5), [255, 0, 10]);
        // 255 - 155 * 0.5 = 177.5.
        assert_eq!(bytes(&g, 0.75), [177, 100, 10]);
        assert_eq!([bytes(&g, -1.0), bytes(&g, 1.0), bytes(&g, 7.0)], [[0, 255, 10], [100, 200, 10], [100, 200, 10]]);
        assert_eq!(Gradient::new(&stored(&g)).at(0.25), [127.0, 127.0, 10.0].map(|c| c * (1.0 / 255.0)));
    }

    #[test]
    fn few_and_close_stops() {
        assert_eq!(bytes(&[], 0.5), [255; 3]);
        assert_eq!([0.1, 0.3, 0.9].map(|t| bytes(&[(0.3, [1, 2, 3])], t)), [[1, 2, 3]; 3]);
        let g = [(0.0, [0; 3]), (0.5, [10; 3]), (0.500_001, [200; 3]), (1.0, [255; 3])];
        assert_eq!([bytes(&g, 0.5), bytes(&g, 0.500_001)], [[10; 3], [200; 3]]);
        assert_eq!(bytes(&g, f32::NAN), [255; 3]);
        // Stops less than 0.00001 apart are not blended.
        let joined = [(0.0, [0; 3]), (0.000_008, [200; 3])];
        assert_eq!(bytes(&joined, 0.000_004), [0; 3]);
    }

    #[test]
    fn a_texture_of_a_gradient() {
        let row = texels(&stored(&[(0.25, [0, 100, 9]), (0.75, [64, 0, 9])]));
        assert_eq!([row[0], row[16], row[63]], [[0, 100, 9, 255], [0, 100, 9, 255], [64, 0, 9, 255]]);
        // Texel 17 is 1/32 of the way: 2 and 100 - 3.125.
        assert_eq!([row[17], row[32]], [[2, 96, 9, 255], [32, 50, 9, 255]]);
        assert_eq!(texels(&stored(&[])), [[255; 4]; 64]);
        // The last texel does not reach the end.
        assert_eq!(texels(&stored(&[(0.0, [0; 3]), (1.0, [255; 3])]))[63], [251, 251, 251, 255]);
    }

    #[test]
    fn unsorted_stops_follow_the_search() {
        let g = [(0.0, [0; 3]), (0.9, [90; 3]), (0.4, [40; 3]), (1.0, [100; 3])];
        // The middle, 0.9, sends 0.5 to the left.
        assert_eq!(bytes(&g, 0.5), [50; 3]);
    }
}
