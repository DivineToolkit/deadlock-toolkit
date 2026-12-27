//! The place and the number by which whole effects are drawn far to near.

use crate::bounds::NOTHING;
use crate::math::{add, scale, sub, Vec3};
use crate::step::Sim;

impl Sim {
    /// Where the game takes the effect to be when it draws the see-through things far to near (`1C8C0`): at the control point
    /// [`Definition::sort_point`](crate::Definition), otherwise in the middle of the box round all it shows, with the systems below.
    /// Without a box that is the origin of the world.
    ///
    /// For an effect with `m_bInfiniteBounds` the origin is this crate's choice. The engine does not measure such an effect
    /// (`4A1E0`), does not set the box when it makes one (`374C0`), and its allocator does not clear memory that was in use
    /// before: the box holds what was left there, and is at the origin only in fresh memory. Four operators, those of
    /// diffusion and density, measure it all the same (`4A850`), and from then on the engine has a true box; not followed here.
    ///
    /// Only the system an effect starts with has such a place: those below it are drawn with it, and what they say of it counts
    /// for nothing.
    pub fn sort_place(&self) -> Vec3 {
        match self.program().definition().sort_point {
            Some(point) => self.points().get(point).position,
            None => {
                let [low, high] = self.measure().unwrap_or(NOTHING);
                scale(add(high, low), 0.5)
            }
        }
    }

    /// How far the effect counts as being from `eye`, in hundredths of a unit: the distance to
    /// [`sort_place`](Sim::sort_place) and [`Definition::sort_bias`](crate::Definition), not below 0 (`1C8C0`). The game
    /// draws the one with the greatest number first (`1BBE0`); a bias above 0 puts an effect behind others.
    pub fn sort_distance(&self, eye: Vec3) -> i32 {
        let [x, y, z] = sub(self.sort_place(), eye);
        let distance = ((y * y + z * z) + x * x).sqrt();
        ((distance + self.program().definition().sort_bias) * 100.0).max(0.0) as i32
    }
}
