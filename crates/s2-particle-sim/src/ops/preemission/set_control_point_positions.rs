// Puts up to four control points at places given in the world or relative to another point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_SetControlPointPositions", list: List::PreEmission, engine: &[0x282860, 0x3730D0, 0x367140, 0x360E0, 0x3E9D0], notes: &[], build };

struct Places {
    points: [(usize, Vec3); 4],
    head: usize,
    world: bool,
    orient: bool,
    once: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let mut points = [(0, [0.0; 3]); 4];
    let fields = [("m_nCP1", "m_vecCP1Pos"), ("m_nCP2", "m_vecCP2Pos"), ("m_nCP3", "m_vecCP3Pos"), ("m_nCP4", "m_vecCP4Pos")];
    for (to, (point, position)) in points.iter_mut().zip(fields) {
        // A number that is no point sets nothing.
        *to = (usize::try_from(b.int(point)?).unwrap_or(usize::MAX), b.vector(position)?);
    }
    let head = usize::try_from(b.int("m_nHeadLocation")?).unwrap_or(0);
    let world = b.bool("m_bUseWorldLocation")?;
    let orient = b.bool("m_bOrient")?;
    let once = b.bool("m_bSetOnce")?;
    Ok(Built::operator(Places { points, head, world, orient, once }))
}

/// A place on a point's own axes, summed as the engine sums it.
fn placed(head: &ControlPoint, [x, y, z]: Vec3) -> Vec3 {
    std::array::from_fn(|k| (head.left[k] * y + head.position[k]) + (head.forward[k] * x + head.up[k] * z))
}

impl Operator for Places {
    /// Whether it has run.
    type State = bool;

    fn access(&self) -> Access {
        Access::default()
    }

    fn run(&self, done: &mut bool, cx: &mut StepCx, _strength: f32) {
        if self.once && std::mem::replace(done, true) {
            return;
        }
        if self.world {
            for (point, position) in self.points {
                cx.place_point(point, position);
            }
            return;
        }
        // As it is before any of the four is set, though one of them may be it.
        let head = cx.points.get(self.head);
        for (point, position) in self.points {
            cx.place_point(point, placed(&head, position));
        }
        if self.orient {
            let head = cx.points.get(self.head);
            for (point, _) in self.points {
                cx.orient_point(point, [head.forward, head.left, head.up]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head() -> ControlPoint {
        ControlPoint { position: [10.0, 20.0, 30.0], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 2.0] }
    }

    // 3730D0: forward takes the first number, left the second, up the third.
    #[test]
    fn a_place_is_on_the_axes_of_the_point() {
        assert_eq!(placed(&head(), [1.0, 2.0, 3.0]), [8.0, 21.0, 36.0]);
        assert_eq!(placed(&head(), [0.0; 3]), [10.0, 20.0, 30.0]);
    }

    // 282894: in the world the numbers are the place.
    #[test]
    fn an_unturned_point_only_moves() {
        assert_eq!(placed(&ControlPoint::at([1.0, -1.0, 0.5]), [2.0, 3.0, 4.0]), [3.0, 2.0, 4.5]);
    }

    // 367140: the second axis is added to the place first, then the sum of the other two, so each addition rounds away.
    #[test]
    fn the_sum_keeps_the_order_of_the_engine() {
        let point = ControlPoint::at([1.0, 16_777_216.0, 0.0]);
        let turned = ControlPoint { forward: [0.0, 1.0, 0.0], ..point };
        assert_eq!(placed(&turned, [1.0, 1.0, 0.0])[1], 16_777_216.0);
    }
}
