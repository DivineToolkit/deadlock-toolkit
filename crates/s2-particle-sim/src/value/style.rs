use s2_particle::typed;

use super::curve::Curve;
use super::gradient::Gradient;
use crate::draw::linear;
use crate::math::{finite, Vec3};

/// How a light flickers: one of the game's named light styles, a curve of brightness over seconds that starts over at its end.
#[derive(Debug, Clone, PartialEq)]
pub struct LightStyle {
    /// Without keys the light stays as it is.
    dimmer: Option<Curve>,
    /// Where the curve begins, and its length.
    domain: [f32; 2],
    colors: Option<Gradient>,
}

impl LightStyle {
    /// From an entry's `dimmer` and its colours, if it has any. Fails on a tangent of no known name.
    pub fn new(dimmer: &typed::Curve, colors: Option<&typed::Gradient>) -> Result<LightStyle, String> {
        let [from, to] = [dimmer.domain_min[0], dimmer.domain_max[0]].map(finite);
        let curve = (!dimmer.keys.is_empty()).then(|| Curve::new(dimmer)).transpose()?;
        Ok(LightStyle { dimmer: curve, domain: [from, to - from], colors: colors.map(Gradient::new) })
    }

    /// What it multiplies the linear colour of a light by (client `1813A9640`). That the client's gradients and
    /// the slopes it gives a curve on load are those of particles is inferred.
    pub(crate) fn at(&self, time: f32) -> Vec3 {
        let [from, length] = self.domain;
        let time = if length > 0.0 { from + (time - from) % length } else { time };
        let dimmed = self.dimmer.as_ref().map_or(1.0, |c| c.at_in_client(time));
        self.colors.as_ref().map_or([1.0; 3], |g| g.bytes(time).map(linear)).map(|v| v * dimmed)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{curve, gradient};
    use super::*;

    #[test]
    fn it_starts_over_and_stays_in_its_domain() {
        let mut stored = curve::stored(&[(1.0, 1.0), (2.0, 3.0), (3.0, 1.0)], "LINEAR", [3.0, 2.0]);
        stored.domain_min = [1.0, 1.25];
        let style = LightStyle::new(&stored, None).unwrap();
        assert_eq!([1.0, 1.25, 2.0, 2.75, 3.25, 5.25].map(|t| style.at(t)[0]), [1.25, 1.5, 2.0, 1.5, 1.5, 1.5]);
    }

    #[test]
    fn one_key_gives_the_time() {
        let mut stored = curve::stored(&[(0.0, 5.0)], "LINEAR", [4.0, 2.0]);
        stored.domain_min = [0.0, 0.5];
        let style = LightStyle::new(&stored, None).unwrap();
        assert_eq!([0.25, 1.5, 3.0, 5.0].map(|t| style.at(t)[0]), [0.5, 1.5, 2.0, 1.0]);
    }

    #[test]
    fn its_colours_are_made_linear() {
        let colors = gradient::stored(&[(0.0, [255, 128, 0])]);
        let half = curve::stored(&[(0.0, 0.5), (1.0, 0.5)], "LINEAR", [1.0, 1.0]);
        assert_eq!(LightStyle::new(&half, Some(&colors)).unwrap().at(0.5), [0.5, linear(128) * 0.5, 0.0]);
        assert_eq!(LightStyle::new(&typed::Curve::default(), None).unwrap().at(7.0), [1.0; 3]);
    }
}
