// Places new particles one after another on a box of points round a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_CreateOnGrid", list: List::Initializers, engine: &[0x139000, 0x138FE0, 0x3730D0], notes: &[], build };

struct Grid {
    count: [FloatValue; 3],
    spacing: [FloatValue; 3],
    point: usize,
    /// Whether the grid is on the point's axes.
    local: bool,
    /// Whether the point is the middle of the grid rather than a corner.
    center: bool,
    /// Whether only the places on the outside are taken.
    hollow: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let count = [b.float_input("m_nXCount")?, b.float_input("m_nYCount")?, b.float_input("m_nZCount")?];
    let spacing = [b.float_input("m_nXSpacing")?, b.float_input("m_nYSpacing")?, b.float_input("m_nZSpacing")?];
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    let local = b.bool("m_bLocalSpace")?;
    let center = b.bool("m_bCenter")?;
    let hollow = b.bool("m_bHollow")?;
    Ok(Built::initializer(Grid { count, spacing, point, local, center, hollow }))
}

/// Carries a row or a layer that is full over to the next.
fn carry(next: &mut Vec3, count: Vec3) {
    if next[0] >= count[0] {
        next[0] = 0.0;
        next[1] += 1.0;
    }
    if next[1] >= count[1] {
        next[1] = 0.0;
        next[2] += 1.0;
    }
    if next[2] >= count[2] {
        next[2] = 0.0;
    }
}

/// Whether a place is on the outside; a side one place wide makes none so.
fn outside(at: Vec3, count: Vec3) -> bool {
    (0..3).any(|k| count[k] != 1.0 && (at[k] == 0.0 || at[k] == count[k] - 1.0))
}

/// The place the next particle takes, carried on to it from where the last one left.
fn settle(next: &mut Vec3, count: Vec3, hollow: bool) {
    carry(next, count);
    if !hollow || outside(*next, count) {
        return;
    }
    // Without a side there is no outside to look for.
    let Some(k) = (0..3).find(|&k| count[k] != 1.0) else { return };
    // The engine goes there place by place, and never arrives on a side past 2^24.
    let end = count[k] - 1.0;
    if end > next[k] && end.fract() == 0.0 {
        next[k] = end;
    } else {
        // A side that is no whole number has no last place, and every row starts on the outside.
        next[k] = count[k];
        carry(next, count);
    }
}

/// A point on a control point's axes, in the world.
fn placed(p: &ControlPoint, [x, y, z]: Vec3) -> Vec3 {
    std::array::from_fn(|k| (p.forward[k] * x + p.up[k] * z) + (p.left[k] * y + p.position[k]))
}

impl Initializer for Grid {
    /// The place the next particle takes, counted in places along each side.
    type State = Vec3;

    fn access(&self) -> Access {
        Access { writes: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    /// The grid is filled on from where it was.
    fn restart(&self, _: &mut Vec3, _: &mut StepCx) {}

    fn run(&self, next: &mut Vec3, cx: &mut StepCx, new: Range<usize>) {
        let count = self.count.each_ref().map(|v| v.collection(cx).max(1.0));
        let spacing = self.spacing.each_ref().map(|v| v.collection(cx));
        let point = cx.points.get(self.point);
        let half: Vec3 = if self.center { std::array::from_fn(|k| (count[k] - 1.0) * 0.5 * spacing[k]) } else { [0.0; 3] };
        let corner = if self.local { point.position } else { math::sub(point.position, half) };
        for i in new {
            settle(next, count, self.hollow);
            let at = math::mul(*next, spacing);
            let position = if self.local { placed(&point, math::sub(at, half)) } else { math::add(at, corner) };
            cx.particles.set_vector(Attribute::POSITION, i, position);
            cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, position);
            next[0] += 1.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk<const N: usize>(count: Vec3, hollow: bool) -> [Vec3; N] {
        let mut next = [0.0; 3];
        [(); N].map(|()| {
            settle(&mut next, count, hollow);
            let at = next;
            next[0] += 1.0;
            at
        })
    }

    /// As the engine does it.
    fn settle_by_steps(next: &mut Vec3, count: Vec3) {
        carry(next, count);
        while count != [1.0; 3] && !outside(*next, count) {
            next[0] += 1.0;
            carry(next, count);
        }
    }

    // 139D41 to 139DFC
    #[test]
    fn the_inside_is_passed_over_at_once() {
        let sides = [1.0, 1.5, 2.0, 2.25, 3.0, 4.0, 5.5, 7.0];
        let side = |n: usize| sides[n % sides.len()];
        for n in 0..sides.len().pow(3) {
            let first = [side(n), side(n / 8), side(n / 64)];
            let (mut a, mut b) = ([0.0; 3], [0.0; 3]);
            for k in 0..400 {
                // The sides may change while the grid is filled.
                let count = if k < 200 { first } else { [first[2], side(n / 8 + k / 50), first[0]] };
                settle(&mut a, count, true);
                settle_by_steps(&mut b, count);
                assert_eq!(a, b, "{count:?}, place {k}");
                a[0] += 1.0;
                b[0] += 1.0;
            }
        }
    }

    #[test]
    fn a_side_too_long_to_count_has_its_ends() {
        assert_eq!(walk::<3>([1e30, 1.0, 1.0], true).map(|p| p[0]), [0.0, 1e30, 0.0]);
        assert_eq!(walk::<3>([1.0, 1.0, 1e30], true).map(|p| p[2]), [0.0, 1e30, 0.0]);
        assert_eq!(walk::<3>([f32::INFINITY, 1.0, 1.0], true), [[0.0; 3]; 3]);
    }

    // 139CC3 to 139D13: along x, then y, then z, and over again.
    #[test]
    fn the_places_are_taken_row_by_row() {
        let got = walk::<5>([2.0, 2.0, 1.0], false);
        assert_eq!(got, [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [0.0, 0.0, 0.0]]);
    }

    // 139D25 to 139DFC
    #[test]
    fn a_hollow_grid_passes_over_the_inside() {
        let got = walk::<27>([3.0; 3], true);
        assert!(!got.contains(&[1.0; 3]));
        assert_eq!([got[12], got[13], got[26]], [[0.0, 1.0, 1.0], [2.0, 1.0, 1.0], [0.0; 3]]);
    }

    // 139D41: a side of one place does not count as an outside.
    #[test]
    fn a_flat_grid_hollows_by_its_other_sides() {
        let got = walk::<9>([3.0, 3.0, 1.0], true);
        assert!(!got.contains(&[1.0, 1.0, 0.0]));
    }

    #[test]
    fn a_single_place_is_taken_again_and_again() {
        assert_eq!(walk::<3>([1.0; 3], true), [[0.0; 3]; 3]);
    }
}
