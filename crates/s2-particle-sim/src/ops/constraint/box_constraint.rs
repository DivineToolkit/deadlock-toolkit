// Keeps particles inside a box in the world, about a control point or along its axes.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_BoxConstraint", list: List::Constraints, engine: &[0xEF060, 0x3656C0, 0x366DF0], notes: &[], build };

struct InBox {
    min: VectorValue,
    max: VectorValue,
    /// -1 for a box in the world.
    control_point: i32,
    local: bool,
    radius: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::constraint(InBox {
        min: b.vector_input("m_vecMin")?,
        max: b.vector_input("m_vecMax")?,
        control_point: b.int("m_nCP")?.clamp(-1, 63),
        local: b.bool("m_bLocalSpace")?,
        radius: b.bool("m_bAccountForRadius")?,
    }))
}

/// With a radius the least side wins over the greatest, without one the greatest does.
fn inside(p: Vec3, [min, max]: [Vec3; 2], radius: Option<f32>) -> Vec3 {
    std::array::from_fn(|k| match radius {
        Some(r) => {
            let (low, high) = (r + min[k], max[k] - r);
            let under = if high < p[k] { high } else { p[k] };
            if low > under {
                low
            } else {
                under
            }
        }
        None => {
            let over = if p[k] > min[k] { p[k] } else { min[k] };
            if over < max[k] {
                over
            } else {
                max[k]
            }
        }
    })
}

/// From the world to a point's own space (`3656C0`).
fn inverse(m: &math::Matrix) -> math::Matrix {
    let square = (m[1][0] * m[1][0] + m[0][0] * m[0][0]) + m[2][0] * m[2][0];
    // The square of the scale is taken back out, unless it is near 1.
    let part = if (square - 1.0).abs() < 0.001 || square == 0.0 { 1.0 } else { 1.0 / square };
    std::array::from_fn(|r| {
        let row = [m[0][r], m[1][r], m[2][r]];
        let moved = -((m[2][3] * row[2] + m[1][3] * row[1]) + m[0][3] * row[0]);
        [row[0] * part, row[1] * part, row[2] * part, moved * part]
    })
}

// `366DF0`
fn placed(m: &math::Matrix, [x, y, z]: Vec3) -> Vec3 {
    m.map(|r| ((y * r[1] + z * r[2]) + x * r[0]) + r[3])
}

/// The space the box is in.
enum Space {
    World,
    About(Vec3),
    Along { into: math::Matrix, out: math::Matrix },
}

impl Space {
    /// Where a particle goes, and whether that is another place in the box's space.
    fn held(&self, p: Vec3, sides: [Vec3; 2], radius: Option<f32>) -> (Vec3, bool) {
        let there = match self {
            Space::World => p,
            Space::About(at) => math::sub(p, *at),
            Space::Along { into, .. } => placed(into, p),
        };
        let held = inside(there, sides, radius);
        let back = match self {
            Space::World => held,
            Space::About(at) => math::add(*at, held),
            Space::Along { out, .. } => placed(out, held),
        };
        (back, held != there)
    }
}

impl Constraint for InBox {
    type State = ();

    fn access(&self) -> Access {
        let position = Attribute::POSITION.set();
        let reads = if self.radius { position | Attribute::RADIUS.set() } else { position };
        Access { reads, writes: position, ..Access::default() }
    }

    fn enforce(&self, _: &mut (), cx: &mut StepCx) -> bool {
        let sides = [self.min.collection(cx), self.max.collection(cx)];
        let space = match usize::try_from(self.control_point) {
            Err(_) => Space::World,
            Ok(i) if !self.local => Space::About(cx.points.get(i).position),
            Ok(i) => {
                let point = cx.points.get(i);
                let out = std::array::from_fn(|k| [point.forward[k], point.left[k], point.up[k], point.position[k]]);
                Space::Along { into: inverse(&out), out }
            }
        };
        let mut moved = false;
        for i in 0..cx.particles.lanes() {
            let radius = self.radius.then(|| cx.particles.float(Attribute::RADIUS, i));
            let (p, changed) = space.held(cx.particles.vector(Attribute::POSITION, i), sides, radius);
            moved |= changed;
            cx.particles.set_vector(Attribute::POSITION, i, p);
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDES: [Vec3; 2] = [[-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]];

    // EF9A0 to EFA40
    #[test]
    fn a_particle_outside_comes_to_the_wall() {
        assert_eq!(inside([5.0, -5.0, 0.5], SIDES, None), [1.0, -2.0, 0.5]);
        assert_eq!(inside([5.0, -5.0, 0.5], SIDES, Some(0.5)), [0.5, -1.5, 0.5]);
    }

    #[test]
    fn a_box_too_small_for_the_radius_goes_by_the_least_side() {
        assert_eq!(inside([0.0; 3], SIDES, Some(2.0)), [1.0, 0.0, -0.0]);
        assert_eq!(inside([0.0; 3], [[2.0; 3], [1.0; 3]], None), [1.0; 3]);
    }

    #[test]
    fn a_turned_point_turns_the_box() {
        // Forward is +Y and left is -X, at (10, 0, 0).
        let out: math::Matrix = [[0.0, -1.0, 0.0, 10.0], [1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let space = Space::Along { into: inverse(&out), out };
        assert_eq!(space.held([10.0, 5.0, 0.0], SIDES, None), ([10.0, 1.0, 0.0], true));
        assert_eq!(space.held([10.0, 0.5, 0.0], SIDES, None), ([10.0, 0.5, 0.0], false));
    }

    #[test]
    fn about_a_point_the_box_moves_with_it() {
        assert_eq!(Space::About([10.0, 0.0, 0.0]).held([13.0, 0.0, 0.0], SIDES, None), ([11.0, 0.0, 0.0], true));
    }
}
