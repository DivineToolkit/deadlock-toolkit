// Sets or pushes a number by noise taken at the particle's position.
use s2_particle_sim::noise;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_Noise", list: List::Operators, engine: &[0x1D4F30, 0x1D4E40], notes: &[], build };

struct Noise {
    field: Attribute,
    min: f32,
    max: f32,
    scale: f32,
    additive: bool,
    /// Per second, along x only.
    animation: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let mut ends = [b.float("m_flOutputMin")?, b.float("m_flOutputMax")?];
    if matches!(field, Attribute::ROTATION | Attribute::YAW | Attribute::PITCH) {
        ends = ends.map(|v| v * 0.017453292);
    }
    Ok(Built::operator(Noise {
        field,
        min: ends[0],
        max: ends[1],
        scale: b.float("m_fl4NoiseScale")?,
        additive: b.bool("m_bAdditive")?,
        animation: b.float("m_flNoiseAnimationTimeScale")?,
    }))
}

impl Noise {
    /// The middle of the range and half its width; adding, for one step.
    fn range(&self, dt: f32) -> [f32; 2] {
        let half = (self.max - self.min) * 0.5;
        let middle = self.min + half;
        if self.additive {
            [middle * dt, half * dt]
        } else {
            [middle, half]
        }
    }

    fn at(&self, position: Vec3, time: f32) -> f32 {
        let mut p = math::scale(position, self.scale);
        p[0] += self.animation * time;
        noise::value(p)
    }
}

impl Operator for Noise {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), writes: self.field.set(), ..Access::default() }
    }

    // The engine does not ask for the strength.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let [middle, half] = self.range(cx.time.dt);
        for i in 0..cx.particles.lanes() {
            let mut v = self.at(cx.particles.vector(Attribute::POSITION, i), cx.time.current) * half + middle;
            if self.additive {
                v += cx.particles.float(self.field, i);
            }
            cx.particles.set_float(self.field, i, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(additive: bool) -> Noise {
        Noise { field: Attribute::RADIUS, min: 2.0, max: 10.0, scale: 0.5, additive, animation: 3.0 }
    }

    // 1D4F6B to 1D500A
    #[test]
    fn the_range_as_middle_and_half() {
        assert_eq!(op(false).range(0.25), [6.0, 4.0]);
        assert_eq!(op(true).range(0.25), [1.5, 1.0]);
        assert_eq!(op(true).range(0.0), [0.0, 0.0]);
    }

    // 1D505B to 1D5064: the time moves the noise along x only.
    #[test]
    fn the_noise_is_taken_at_the_scaled_position() {
        let p = [1.0, 2.0, 3.0];
        assert_eq!(op(false).at(p, 2.0), noise::value([6.5, 1.0, 1.5]));
        assert_ne!(noise::value([6.5, 1.0, 1.5]), noise::value([0.5, 7.0, 1.5]));
    }

    #[test]
    fn a_range_may_be_empty_or_run_backwards() {
        let range = |min, max| Noise { min, max, ..op(false) }.range(0.25);
        assert_eq!([range(5.0, 5.0), range(10.0, 2.0)], [[5.0, 0.0], [6.0, -4.0]]);
    }
}
