// Turns each particle's position about an axis through a transform.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_MovementRotateParticleAroundAxis",
    list: List::Operators,
    engine: &[0x1FA590, 0x1FA460],
    notes: &[Note::Rounding("the game takes the sine and cosine with its own runtime's functions")],
    build,
};

/// Rows of a turn.
type Matrix = [Vec3; 3];

struct Rotate {
    rate: FloatValue,
    axis: VectorValue,
    transform: TransformValue,
    local: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    Ok(Built::operator(Rotate {
        rate: b.float_input("m_flRotRate")?,
        axis: b.vector_input("m_vecRotAxis")?,
        transform: b.transform("m_TransformInput")?,
        local: b.bool("m_bLocalSpace")?,
    }))
}

/// The axis with length 1; none is up (`123930`).
fn direction(axis: Vec3) -> Vec3 {
    let unit = math::unit([axis[0], axis[1], axis[2]]);
    if unit == [0.0; 3] {
        [0.0, 0.0, 1.0]
    } else {
        unit
    }
}

/// The turn about a unit axis by `degrees` (`365540`).
fn turn(axis: Vec3, degrees: f32) -> Matrix {
    let (sin, cos) = (degrees * 0.017453292).sin_cos();
    let [x, y, z] = axis;
    let rest = 1.0 - cos;
    [
        [(1.0 - x * x) * cos + x * x, (y * x) * rest - sin * z, (z * x) * rest + sin * y],
        [(y * x) * rest + sin * z, (1.0 - y * y) * cos + y * y, (y * z) * rest - sin * x],
        [(z * x) * rest - sin * y, (y * z) * rest + sin * x, (1.0 - z * z) * cos + z * z],
    ]
}

/// `p` moved `strength` of the way to where the turn about `center` takes it.
fn moved(m: &Matrix, p: Vec3, center: Vec3, strength: f32) -> Vec3 {
    let d = math::sub(p, center);
    std::array::from_fn(|k| ((((m[k][0] * d[0] + m[k][1] * d[1]) + m[k][2] * d[2]) + (center[k] - p[k])) * strength) + p[k])
}

impl Operator for Rotate {
    type State = ();

    fn access(&self) -> Access {
        let both = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads: both, writes: both, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let degrees = cx.time.dt * self.rate.collection(cx);
        let mut axis = direction(self.axis.collection(cx));
        let transform = self.transform.at(&cx.points, &cx.time, cx.time.current);
        if self.local {
            axis = math::rotate(transform.rotation, axis);
        }
        let m = turn(axis, degrees);
        for i in 0..cx.particles.lanes() {
            // The previous position turns with it, so the particle gains no speed.
            for field in [Attribute::POSITION, Attribute::PREVIOUS_POSITION] {
                let v = moved(&m, cx.particles.vector(field, i), transform.position, strength);
                cx.particles.set_vector(field, i, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
    }

    // 365540: right-handed, in degrees.
    #[test]
    fn a_quarter_turn_about_up() {
        let m = turn([0.0, 0.0, 1.0], 90.0);
        close(moved(&m, [3.0, 1.0, 5.0], [1.0, 1.0, 0.0], 1.0), [1.0, 3.0, 5.0]);
        close(moved(&turn([1.0, 0.0, 0.0], 90.0), [0.0, 2.0, 0.0], [0.0; 3], 1.0), [0.0, 0.0, 2.0]);
    }

    // 1FA9D0: the strength goes part of the straight way, not part of the angle.
    #[test]
    fn half_strength_goes_halfway_along_the_chord() {
        close(moved(&turn([0.0, 0.0, 1.0], 180.0), [4.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.5), [1.0, 0.0, 0.0]);
    }

    // 123930
    #[test]
    fn no_axis_is_up_and_others_have_length_1() {
        assert_eq!(direction([0.0; 3]), [0.0, 0.0, 1.0]);
        assert_eq!(direction([0.0, 4.0, 0.0]), [0.0, 1.0, 0.0]);
    }
}
