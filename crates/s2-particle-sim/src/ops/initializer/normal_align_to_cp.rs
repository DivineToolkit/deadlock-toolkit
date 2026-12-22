// Points each new particle's normal along an axis of a transform.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_INIT_NormalAlignToCP", list: List::Initializers, engine: &[0x15B960], notes: &[], build };

struct NormalAlign {
    transform: TransformValue,
    axis: i64,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let transform = b.transform("m_transformInput")?;
    let axis = b.choice("m_nControlPointAxis")?;
    Ok(Built::initializer(NormalAlign { transform, axis }))
}

/// X, Y and Z, then the same three turned round; anything else is X.
fn normal(rotation: math::Quat, axis: i64) -> Vec3 {
    let (unit, back) = match axis {
        1 => ([0.0, 1.0, 0.0], false),
        2 => ([0.0, 0.0, 1.0], false),
        3 => ([1.0, 0.0, 0.0], true),
        4 => ([0.0, 1.0, 0.0], true),
        5 => ([0.0, 0.0, 1.0], true),
        _ => ([1.0, 0.0, 0.0], false),
    };
    let turned = math::rotate(rotation, unit);
    if back {
        turned.map(|v| 0.0 - v)
    } else {
        turned
    }
}

impl Initializer for NormalAlign {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::CREATION_TIME.set(), writes: Attribute::NORMAL.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        for i in new {
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let rotation = self.transform.at(&cx.points, &cx.time, born).rotation;
            cx.particles.set_vector(Attribute::NORMAL, i, normal(rotation, self.axis));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 15BA63: a quarter turn about Z takes +X to +Y and +Y to -X.
    #[test]
    fn each_axis_and_its_opposite() {
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let quarter = [0.0, 0.0, half, half];
        let near = |a: Vec3, b: Vec3| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6);
        let expected = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]];
        for (axis, want) in (0..).zip(expected) {
            assert!(near(normal(quarter, axis), want), "{axis}: {:?}", normal(quarter, axis));
        }
        assert_eq!(normal(math::IDENTITY, 9), [1.0, 0.0, 0.0]);
    }
}
