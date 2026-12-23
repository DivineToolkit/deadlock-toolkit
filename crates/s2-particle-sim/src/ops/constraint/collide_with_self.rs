// Pushes particles out of each other's radius.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_CollideWithSelf", list: List::Constraints, engine: &[0xEA650], notes: &[], build };

struct WithSelf {
    radius_scale: FloatValue,
    /// Four neighbours are left alone when none of them is faster than this.
    min_speed: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::constraint(WithSelf { radius_scale: b.float_input("m_flRadiusScale")?, min_speed: b.float_input("m_flMinimumSpeed")? }))
}

/// `at` out of the reach of another at `from`, `reach` being both radii.
fn apart(at: Vec3, from: Vec3, reach: f32, reciprocal: Reciprocal) -> Option<Vec3> {
    let d = math::sub(at, from);
    let square = d[2] * d[2] + (d[1] * d[1] + d[0] * d[0]);
    let touching = square < reach * reach;
    if !touching {
        return None;
    }
    let safe = if square.abs() < f32::MIN_POSITIVE { f32::from_bits(f32::EPSILON.to_bits() | square.to_bits()) } else { square };
    let root = reciprocal.root(safe);
    let per = (root * (3.0 - (root * root) * square)) * 0.5;
    Some(std::array::from_fn(|k| reach * (d[k] * per) + from[k]))
}

impl Constraint for WithSelf {
    type State = ();

    fn access(&self) -> Access {
        let position = Attribute::POSITION.set();
        let reads = position | Attribute::PREVIOUS_POSITION.set() | Attribute::RADIUS.set();
        Access { reads, writes: position, ..Access::default() }
    }

    fn enforce(&self, _: &mut (), cx: &mut StepCx) -> bool {
        let scale = self.radius_scale.reader(cx);
        let gated = self.min_speed.literal().is_none_or(|v| v > 0.0);
        let min_speed = gated.then(|| self.min_speed.reader(cx));
        let mut moved = false;
        for first in (0..cx.particles.lanes()).step_by(4) {
            let lanes = first..first + 4;
            if let Some(min) = &min_speed {
                let fast = lanes.clone().any(|i| {
                    let d = math::sub(cx.particles.vector(Attribute::POSITION, i), cx.particles.vector(Attribute::PREVIOUS_POSITION, i));
                    // The engine reads the first block's speeds for every block.
                    let speed = min.at(cx, i - first);
                    // Against the step's length, not its square.
                    (speed * speed) * cx.time.dt < d[2] * d[2] + (d[1] * d[1] + d[0] * d[0])
                });
                if !fast {
                    continue;
                }
            }
            let own: [f32; 4] = std::array::from_fn(|k| scale.at(cx, first + k) * cx.particles.float(Attribute::RADIUS, first + k));
            for other in 0..cx.particles.len() {
                let size = scale.at(cx, other) * cx.particles.float(Attribute::RADIUS, other);
                let from = cx.particles.vector(Attribute::POSITION, other);
                for (i, own) in lanes.clone().zip(own) {
                    if let Some(p) = apart(cx.particles.vector(Attribute::POSITION, i), from, size + own, cx.reciprocal) {
                        moved = true;
                        cx.particles.set_vector(Attribute::POSITION, i, p);
                    }
                }
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pushed(at: Vec3, from: Vec3, reach: f32) -> Option<Vec3> {
        apart(at, from, reach, Reciprocal::Exact)
    }

    // EAAA0 to EAB30
    #[test]
    fn one_inside_the_reach_goes_to_its_edge() {
        assert_eq!(pushed([3.0, 0.0, 0.0], [1.0, 0.0, 0.0], 4.0), Some([5.0, 0.0, 0.0]));
        assert_eq!(pushed([0.0, 1.0, 0.0], [0.0; 3], 2.0), Some([0.0, 2.0, 0.0]));
    }

    #[test]
    fn one_at_the_edge_or_beyond_stays() {
        assert_eq!(pushed([2.0, 0.0, 0.0], [0.0; 3], 2.0), None);
        assert_eq!(pushed([9.0, 0.0, 0.0], [0.0; 3], 2.0), None);
    }

    #[test]
    fn a_particle_meets_itself_and_stays() {
        assert_eq!(pushed([7.0, 8.0, 9.0], [7.0, 8.0, 9.0], 2.0), Some([7.0, 8.0, 9.0]));
        assert_eq!(pushed([7.0; 3], [7.0; 3], 0.0), None);
    }
}
