// Removes the particles on one side of a plane at a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_PlaneCull",
    list: List::Operators,
    engine: &[0x1F1620],
    notes: &[Note::Rounding("the plane's direction is made unit length with the processor's approximate root")],
    build,
};

struct Cull {
    point: usize,
    direction: VectorValue,
    local: bool,
    offset: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = b.int("m_nPlaneControlPoint")?.clamp(0, 63) as usize;
    let direction = b.vector_input("m_vecPlaneDirection")?;
    let local = b.bool("m_bLocalSpace")?;
    let offset = b.float_or("m_flPlaneOffset", 0.0)?;
    Ok(Built::operator(Cull { point, direction, local, offset }))
}

impl Cull {
    /// The unit normal and a point of the plane.
    fn plane(&self, at: &ControlPoint, direction: Vec3, r: Reciprocal) -> (Vec3, Vec3) {
        let [x, y, z] = if self.local {
            let rows = std::array::from_fn(|k| [at.forward[k], at.left[k], at.up[k]]);
            math::turn(&rows, direction)
        } else {
            direction
        };
        let normal = math::scale([x, y, z], r.refined_root(z * z + (y * y + x * x)));
        (normal, math::sub(at.position, math::scale(normal, self.offset)))
    }
}

/// Whether a position lies behind the plane; on it and a broken one do not.
fn behind(position: Vec3, normal: Vec3, origin: Vec3) -> bool {
    let [x, y, z] = math::sub(position, origin);
    ((y * normal[1] + normal[2] * z) + x * normal[0]) < 0.0
}

impl Operator for Cull {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let direction = self.direction.collection(cx);
        let at = cx.points.get(self.point);
        let (normal, origin) = self.plane(&at, direction, cx.reciprocal);
        let tells = cx.answers(Events::CULLED);
        for i in 0..cx.particles.len() {
            if behind(cx.particles.vector(Attribute::POSITION, i), normal, origin) {
                if tells {
                    cx.raise(Events::CULLED, i);
                }
                cx.kill(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Reciprocal = Reciprocal::Exact;

    fn cull(local: bool, offset: f32) -> Cull {
        Cull { point: 0, direction: [0.0, 0.0, 1.0].into(), local, offset }
    }

    // 1F1900
    #[test]
    fn behind_is_against_the_direction() {
        let (normal, origin) = cull(false, 0.0).plane(&ControlPoint::at([0.0, 0.0, 5.0]), [0.0, 0.0, 2.0], R);
        assert_eq!((normal, origin), ([0.0, 0.0, 1.0], [0.0, 0.0, 5.0]));
        assert!(behind([9.0, 9.0, 4.0], normal, origin));
        assert!(!behind([0.0, 0.0, 5.0], normal, origin) && !behind([0.0, 0.0, 6.0], normal, origin));
        assert!(!behind([f32::NAN, 0.0, 0.0], normal, origin));
    }

    #[test]
    fn the_offset_moves_the_plane_against_the_direction() {
        let (normal, origin) = cull(false, 3.0).plane(&ControlPoint::default(), [4.0, 0.0, 0.0], R);
        assert_eq!((normal, origin), ([1.0, 0.0, 0.0], [-3.0, 0.0, 0.0]));
        assert!(behind([-4.0, 0.0, 0.0], normal, origin) && !behind([-2.0, 0.0, 0.0], normal, origin));
    }

    #[test]
    fn a_local_direction_turns_with_the_point() {
        let mut at = ControlPoint::default();
        (at.forward, at.left, at.up) = ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        assert_eq!(cull(true, 0.0).plane(&at, [1.0, 0.0, 0.0], R).0, [0.0, 1.0, 0.0]);
        assert_eq!(cull(true, 0.0).plane(&at, [0.0, 0.0, 1.0], R).0, [1.0, 0.0, 0.0]);
    }
}
