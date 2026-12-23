// Puts control points of the system, of its parent or of the topmost one where its particles are, a particle each.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetControlPointsToParticle", list: List::Operators, engine: &[0x1E05B0, 0x1E0570, 0x1E05F0, 0x1E06C0], notes: &[], build };

const POINTS: i32 = 64;

/// Which way a point is turned.
const VELOCITY: i64 = 0;
const NORMAL: i64 = 1;
const ROTATION: i64 = 2;

struct SetPoints {
    first: i32,
    number: i32,
    source: i32,
    reverse: bool,
    way: Option<i64>,
    /// 0 for the system's own points, 1 for its parent's, anything else for the topmost system's.
    owner: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let small = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let first = small(b.int("m_nFirstControlPoint")?.into());
    let number = small(b.int("m_nNumControlPoints")?.into());
    let source = small(b.int("m_nFirstSourcePoint")?.into());
    let reverse = b.bool("m_bReverse")?;
    let orient = b.bool("m_bSetOrientation")?;
    let way = b.choice("m_nOrientationMode")?;
    let owner = b.choice("m_nSetParent")?;
    Ok(Built::operator(SetPoints { first, number, source, reverse, way: orient.then_some(way), owner }))
}

impl SetPoints {
    /// The first point and how many are set, with `count` particles.
    fn points(&self, count: i32) -> (i32, i32) {
        let first = self.first.clamp(0, POINTS - 1);
        let number = self.number.min(POINTS.saturating_sub(self.source));
        (first, count.saturating_sub(self.source).min(number).min(POINTS - first))
    }

    /// The particle the `k`th point goes to.
    fn particle(&self, k: i32, count: i32) -> Option<usize> {
        let at = if self.reverse { count.wrapping_sub(k).wrapping_sub(self.source).wrapping_sub(1) } else { k.wrapping_add(self.source) };
        usize::try_from(at.max(0).min(count - 1)).ok()
    }

    /// Forward, left and up for a particle.
    fn axes(&self, cx: &StepCx, i: usize) -> Option<[Vec3; 3]> {
        let vector = |a| cx.particles.vector(a, i);
        let forward = match self.way? {
            VELOCITY => math::unit(math::sub(vector(Attribute::POSITION), vector(Attribute::PREVIOUS_POSITION))),
            NORMAL => math::unit(vector(Attribute::NORMAL)),
            ROTATION => {
                let angles = [Attribute::PITCH, Attribute::YAW, Attribute::ROTATION].map(|a| cx.particles.float(a, i) * 57.295_776);
                return Some(math::to_axes(math::from_angles(angles)));
            }
            _ => return None,
        };
        (forward != [0.0; 3] && !forward[0].is_nan()).then(|| {
            let (left, up) = math::basis(forward);
            [forward, left, up]
        })
    }
}

impl Operator for SetPoints {
    type State = ();

    fn access(&self) -> Access {
        let turned = match self.way {
            Some(NORMAL) => Attribute::NORMAL.set(),
            Some(ROTATION) => Attribute::PITCH.set() | Attribute::YAW.set() | Attribute::ROTATION.set(),
            _ => Attribute::POSITION.set(),
        };
        // Slot 17: removals keep the order of birth.
        Access { reads: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | turned, keep_order: true, ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let count = i32::try_from(cx.particles.len()).unwrap_or(i32::MAX);
        let (first, number) = self.points(count);
        for k in 0..number.max(0) {
            // With no particle the engine reads an unused place; taken as 0 here.
            let place = self.particle(k, count);
            let position = place.map_or([0.0; 3], |i| cx.particles.vector(Attribute::POSITION, i));
            let point = (first + k) as usize;
            match self.owner {
                0 => cx.place_point(point, position),
                owner => cx.place_point_above(owner != 1, point, position),
            };
            if let Some(axes) = place.and_then(|i| self.axes(cx, i)) {
                match self.owner {
                    0 => cx.orient_point(point, axes),
                    owner => cx.orient_point_above(owner != 1, point, axes),
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(first: i32, number: i32, source: i32, reverse: bool) -> SetPoints {
        SetPoints { first, number, source, reverse, way: None, owner: 0 }
    }

    // 1E06D2 to 1E0710
    #[test]
    fn there_is_a_point_for_each_particle_that_is_left() {
        assert_eq!(set(1, 8, 0, false).points(3), (1, 3));
        assert_eq!(set(1, 2, 0, false).points(100), (1, 2));
        assert_eq!(set(1, 8, 2, false).points(5), (1, 3));
        assert_eq!(set(1, 8, 9, false).points(5), (1, -4));
    }

    // 1E05B0 to 1E05E8: the first point stays inside the 64, and so do the number and the first source together.
    #[test]
    fn the_points_end_at_64() {
        assert_eq!(set(90, 8, 0, false).points(20), (63, 1));
        assert_eq!(set(-4, 80, 0, false).points(200), (0, 64));
        assert_eq!(set(0, 64, 60, false).points(200), (0, 4));
    }

    // 1E07FF to 1E0833
    #[test]
    fn particles_are_counted_from_either_end_and_held_to_those_there_are() {
        assert_eq!(set(0, 8, 1, false).particle(2, 10), Some(3));
        assert_eq!(set(0, 8, 1, true).particle(2, 10), Some(6));
        assert_eq!(set(0, 8, 0, true).particle(12, 10), Some(0));
        assert_eq!(set(0, 8, -2, false).particle(0, 10), Some(0));
        assert_eq!(set(0, 8, -2, false).particle(0, 0), None);
    }
}
