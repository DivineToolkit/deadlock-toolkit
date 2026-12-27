// Pulls every particle to where it was created, carried along with a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_OP_LerpToInitialPosition", list: List::Operators, engine: &[0x1E5AF0, 0x1E59A0, 0x498A0, 0x52350, 0x366570], notes: &[], build };

struct Lerp {
    point: usize,
    part: FloatValue,
    cache: Attribute,
    scale: FloatValue,
    scales: VectorValue,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = usize::try_from(b.int("m_nControlPointNumber")?).unwrap_or(usize::MAX);
    let part = b.float_input("m_flInterpolation")?;
    let cache = b.attribute("m_nCacheField")?;
    if cache.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nCacheField = {cache}") }));
    }
    let scale = b.float_input("m_flScale")?;
    let scales = b.vector_input("m_vecScale")?;
    Ok(Built::operator(Lerp { point, part, cache, scale, scales }))
}

const IDENTITY: math::Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

fn placed(m: &math::Matrix, p: Vec3) -> Vec3 {
    m.map(|r| ((p[0] * r[0] + p[1] * r[1]) + p[2] * r[2]) + r[3])
}

/// The point's matrix, larger by a number and then along each axis.
fn scaled(m: &math::Matrix, by: f32, [x, y, z]: Vec3) -> math::Matrix {
    let larger = m.map(|[a, b, c, at]| if by == 1.0 { [a, b, c, at] } else { [a * by, b * by, c * by, at] });
    math::after(&larger, &[[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, z, 0.0]])
}

impl Operator for Lerp {
    type State = ();

    fn access(&self) -> Access {
        let all = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set() | self.cache.set();
        Access { reads: all, writes: all, initial: all, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let p = cx.points.get(self.point);
        let now: math::Matrix = std::array::from_fn(|r| [p.forward[r], p.left[r], p.up[r], p.position[r]]);
        let back = math::between(&IDENTITY, &now);
        let part = self.part.reader(cx);
        let now = scaled(&now, self.scale.collection(cx), self.scales.collection(cx));
        for i in 0..cx.particles.lanes() {
            // Until something changes it, the cache is taken for empty.
            let mut kept = cx.particles.vector(self.cache, i);
            let [x, y, z] = math::sub(kept, cx.particles.initial_vector(self.cache, i));
            if ((y * y + z * z) + x * x).sqrt() == 0.0 {
                kept = placed(&back, cx.particles.initial_vector(Attribute::POSITION, i));
                cx.particles.set_vector(self.cache, i, kept);
            }
            let (to, t) = (placed(&now, kept), math::saturate(strength * part.at(cx, i)));
            for field in [Attribute::POSITION, Attribute::PREVIOUS_POSITION] {
                let at = cx.particles.vector(field, i);
                cx.particles.set_vector(field, i, std::array::from_fn(|k| (to[k] - at[k]) * t + at[k]));
            }
        }
    }
}
