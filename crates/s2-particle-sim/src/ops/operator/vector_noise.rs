// Sets or pushes a vector by noise taken at the particle's position.
use s2_particle_sim::noise;
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_VectorNoise", list: List::Operators, engine: &[0x1D5140, 0x1D5100], notes: &[], build };

struct VectorNoise {
    field: Attribute,
    min: Vec3,
    max: Vec3,
    scale: f32,
    additive: bool,
    offset: bool,
    animation: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(VectorNoise {
        field,
        min: b.vector("m_vecOutputMin")?,
        max: b.vector("m_vecOutputMax")?,
        scale: b.float("m_fl4NoiseScale")?,
        additive: b.bool("m_bAdditive")?,
        offset: b.bool("m_bOffset")?,
        animation: b.float("m_flNoiseAnimationTimeScale")?,
    }))
}

/// How far the second point is from the first, and the third from the second (`4E9140` to `4E9190`).
const STEPS: [[u32; 3]; 2] = [[0x47C3_5040, 0x4892_7C08, 0x4B09_5441], [0x47D6_D820, 0x4897_5E18, 0x4B0A_DAE0]];

impl VectorNoise {
    /// The value for a particle at `position`, between the two ends.
    fn at(&self, position: Vec3, time: f32) -> Vec3 {
        let mut p = math::scale(position, self.scale);
        p[0] += self.animation * time;
        let mut numbers = [noise::value(p), 0.0, 0.0];
        for (n, step) in numbers.iter_mut().skip(1).zip(STEPS) {
            p = math::add(p, step.map(f32::from_bits));
            *n = noise::value(p);
        }
        std::array::from_fn(|k| {
            let half = (self.max[k] - self.min[k]) * 0.5;
            numbers[k] * half + (half + self.min[k])
        })
    }
}

impl Operator for VectorNoise {
    type State = ();

    fn access(&self) -> Access {
        let moved = if self.offset { Attribute::PREVIOUS_POSITION.set() } else { AttributeSet::EMPTY };
        Access { reads: Attribute::POSITION.set(), writes: self.field.set() | moved, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        for i in 0..cx.particles.lanes() {
            let value = self.at(cx.particles.vector(Attribute::POSITION, i), cx.time.current);
            // Only adding takes the step and the strength; setting does not.
            if !self.additive {
                cx.particles.set_vector(self.field, i, value);
                continue;
            }
            let by = math::scale(math::scale(value, cx.time.dt), strength);
            let v = math::add(by, cx.particles.vector(self.field, i));
            cx.particles.set_vector(self.field, i, v);
            // A pushed position takes the previous one along, so the particle gains no speed.
            if self.field == Attribute::POSITION {
                let before = math::add(by, cx.particles.vector(Attribute::PREVIOUS_POSITION, i));
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, before);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(min: Vec3, max: Vec3, scale: f32, animation: f32) -> VectorNoise {
        VectorNoise { field: Attribute::TINT, min, max, scale, additive: false, offset: false, animation }
    }

    // 1D5483
    #[test]
    fn a_range_without_width_is_its_value() {
        assert_eq!(op([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], 0.5, 1.0).at([10.0, 20.0, 30.0], 2.0), [1.0, 2.0, 3.0]);
    }

    // 1D5356 to 1D551B: three points, each further than the one before; time moves x only.
    #[test]
    fn three_points_give_the_three_components() {
        let [a, b] = STEPS.map(|s| s.map(f32::from_bits));
        assert_eq!([a, b], [[100_000.5, 300_000.25, 9_000_001.0], [110_000.25, 310_000.75, 9_100_000.0]]);
        let first = [1.0 * 0.5 + 0.25 * 2.0, 1.5, 2.0];
        let second = [first[0] + a[0], first[1] + a[1], first[2] + a[2]];
        let third = [second[0] + b[0], second[1] + b[1], second[2] + b[2]];
        let got = op([-1.0; 3], [1.0; 3], 0.5, 0.25).at([1.0, 3.0, 4.0], 2.0);
        assert_eq!(got, [noise::value(first), noise::value(second), noise::value(third)]);
        // Twice as wide around 3.
        let wide = op([1.0; 3], [5.0; 3], 0.5, 0.25).at([1.0, 3.0, 4.0], 2.0);
        assert_eq!(wide, got.map(|n| n * 2.0 + 3.0));
    }

    #[test]
    fn swapped_ends_mirror_the_noise() {
        let at = |min, max| op(min, max, 0.1, 0.0).at([3.0, 5.0, 7.0], 0.0);
        let (up, down) = (at([-1.0; 3], [1.0; 3]), at([1.0; 3], [-1.0; 3]));
        assert_eq!(down, up.map(|v| -v));
    }
}
