// Turns a vector of every particle about an axis of its own.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RotateVector",
    list: List::Operators,
    engine: &[0x1FAC50, 0x1FABD0, 0x1FABB0, 0x365540],
    notes: &[Note::Rounding("the sine and cosine are the platform's")],
    build,
};

struct Rotate {
    field: Attribute,
    axis: [Vec3; 2],
    /// Degrees a second.
    rate: [f32; 2],
    normalize: bool,
    scale: FloatValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(Rotate {
        field,
        axis: [bound(b.vector("m_vecRotAxisMin")?), bound(b.vector("m_vecRotAxisMax")?)],
        rate: [b.float("m_flRotRateMin")?, b.float("m_flRotRateMax")?],
        normalize: b.bool("m_bNormalize")?,
        scale: b.float_input("m_flScale")?,
    }))
}

/// An axis bound as it is after loading: +Z for none, then of length 1 (`1FABD0`).
fn bound(v: Vec3) -> Vec3 {
    math::unit(if v == [0.0; 3] { [0.0, 0.0, 1.0] } else { v })
}

/// A turn by `degrees` about an axis of length 1 (`365540`).
fn about([x, y, z]: Vec3, degrees: f32) -> [Vec3; 3] {
    let (s, c) = (degrees * f32::from_bits(0x3C8E_FA35)).sin_cos();
    let rest = 1.0 - c;
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (yx, zx, yz) = (y * x * rest, z * x * rest, y * z * rest);
    [[(1.0 - xx) * c + xx, yx - s * z, zx + s * y], [yx + s * z, (1.0 - yy) * c + yy, yz - s * x], [zx - s * y, yz + s * x, (1.0 - zz) * c + zz]]
}

impl Rotate {
    /// Where a particle's number `u` takes the vector in `dt` seconds.
    fn turned(&self, v: Vec3, u: f32, scale: f32, dt: f32, strength: f32) -> Vec3 {
        let [low, high] = self.axis;
        let axis = math::unit(std::array::from_fn(|k| (high[k] - low[k]) * u + low[k]));
        let degrees = (((self.rate[1] - self.rate[0]) * u + self.rate[0]) * scale) * dt;
        let mut out = math::turn(&about(axis, degrees), v);
        if self.normalize {
            out = math::unit(out);
        }
        std::array::from_fn(|k| (out[k] - v[k]) * strength + v[k])
    }
}

impl Operator for Rotate {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: self.field.set() | Attribute::ID.set(), writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let scale = self.scale.reader(cx);
        for i in 0..cx.particles.len() {
            let u = cx.random.at(cx.random.seed().wrapping_add(cx.particles.int(Attribute::ID, i)));
            let v = self.turned(cx.particles.vector(self.field, i), u, scale.at(cx, i), cx.time.dt, strength);
            cx.particles.set_vector(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op() -> Rotate {
        Rotate { field: Attribute::NORMAL, axis: [[0.0, 0.0, 1.0]; 2], rate: [90.0, 180.0], normalize: false, scale: 1.0.into() }
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
    }

    // 1FB1CE to 1FB1FB: the rate lies between the two, times the scale and the step; a quarter turn about +Z takes +X to +Y.
    #[test]
    fn turns_at_its_own_rate() {
        assert!(close(op().turned([1.0, 0.0, 0.0], 0.0, 1.0, 1.0, 1.0), [0.0, 1.0, 0.0]));
        assert!(close(op().turned([1.0, 0.0, 0.0], 1.0, 0.5, 1.0, 1.0), [0.0, 1.0, 0.0]));
        assert!(close(op().turned([1.0, 0.0, 0.0], 0.0, 1.0, 2.0, 1.0), [-1.0, 0.0, 0.0]));
    }

    // 1FB451: the strength blends from the old vector, after the length is put right.
    #[test]
    fn the_blend_comes_after_the_length() {
        let o = Rotate { normalize: true, ..op() };
        assert!(close(o.turned([2.0, 0.0, 0.0], 0.0, 1.0, 1.0, 0.5), [1.0, 0.5, 0.0]));
    }

    // 1FABD0
    #[test]
    fn no_axis_is_up() {
        assert_eq!(bound([0.0; 3]), [0.0, 0.0, 1.0]);
        assert_eq!(bound([0.0, 3.0, 0.0]), [0.0, 1.0, 0.0]);
    }
}
