// Adds a random offset to each new particle's normal.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_NormalOffset", list: List::Initializers, engine: &[0x15BD90, 0xC23E0], notes: &[], build };

struct NormalOffset {
    min: Vec3,
    max: Vec3,
    /// The control point whose axes the offset is counted in, for local coordinates.
    point: Option<usize>,
    normalize: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let min = b.vector("m_OffsetMin")?;
    let max = b.vector("m_OffsetMax")?;
    let point = b.int("m_nControlPointNumber")?.clamp(0, 63) as usize;
    let local = b.bool("m_bLocalCoords")?;
    let normalize = b.bool("m_bNormalize")?;
    Ok(Built::initializer(NormalOffset { min, max, point: local.then_some(point), normalize }))
}

/// The offset counted in a control point's axes.
fn in_axes(point: ControlPoint, [x, y, z]: Vec3) -> Vec3 {
    std::array::from_fn(|k| point.up[k] * z + (point.left[k] * y + point.forward[k] * x))
}

fn moved(normal: Vec3, offset: Vec3, normalize: bool) -> Vec3 {
    let sum = math::add(normal, offset);
    if normalize && sum != [0.0; 3] {
        math::unit(sum)
    } else {
        sum
    }
}

impl Initializer for NormalOffset {
    type State = ();

    fn access(&self) -> Access {
        let normal = Attribute::NORMAL.set();
        Access { reads: normal | Attribute::CREATION_TIME.set(), writes: normal, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        for i in new {
            // The system's seed counts twice here.
            let query = cx.random.reserve(3).wrapping_add(cx.random.seed());
            let mut offset: Vec3 = std::array::from_fn(|k| (self.max[k] - self.min[k]) * cx.random.drawn(query.wrapping_add(k as i32)) + self.min[k]);
            if let Some(point) = self.point {
                let born = cx.particles.float(Attribute::CREATION_TIME, i);
                offset = in_axes(cx.points.born_at_frame(point, &cx.time, born), offset);
            }
            let normal = moved(cx.particles.vector(Attribute::NORMAL, i), offset, self.normalize);
            cx.particles.set_vector(Attribute::NORMAL, i, normal);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 15C0BF to 15C1E0
    #[test]
    fn the_offset_adds_to_the_normal() {
        assert_eq!(moved([0.0, 0.0, 1.0], [3.0, 0.0, 3.0], false), [3.0, 0.0, 4.0]);
        assert_eq!(moved([0.0, 0.0, 1.0], [3.0, 0.0, 3.0], true), [0.6, 0.0, 0.8]);
        // No direction is left as it is.
        assert_eq!(moved([0.0, 0.0, 1.0], [0.0, 0.0, -1.0], true), [0.0; 3]);
    }

    // 367100 with the matrix of C23E0: the columns are the axes.
    #[test]
    fn a_local_offset_is_counted_in_the_axes() {
        let point = ControlPoint { position: [9.0; 3], forward: [0.0, 1.0, 0.0], left: [0.0, 0.0, 1.0], up: [1.0, 0.0, 0.0] };
        assert_eq!(in_axes(point, [2.0, 3.0, 5.0]), [5.0, 2.0, 3.0]);
    }
}
