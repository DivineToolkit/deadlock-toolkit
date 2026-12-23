// Places new particles on the curve a point traces on a circle that rolls round another one.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_CreateInEpitrochoid",
    list: List::Initializers,
    engine: &[0x1282C0, 0x128270],
    notes: &[Note::Rounding("the sine and cosine come from another maths library than the game's")],
    build,
};

struct Epitrochoid {
    /// The axes the curve's two parts go to.
    axes: [Option<usize>; 2],
    radius: [FloatValue; 2],
    offset: FloatValue,
    density: FloatValue,
    transform: TransformValue,
    /// Whether the way along the curve follows the particles' count instead of their creation time.
    count: bool,
    local: bool,
    add: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let components = [b.int("m_nComponent1")?, b.int("m_nComponent2")?];
    let axes = components.map(|c| usize::try_from(c.clamp(-1, 2)).ok());
    let radius = [b.float_input("m_flRadius1")?, b.float_input("m_flRadius2")?];
    let offset = b.float_input("m_flOffset")?;
    let density = b.float_input("m_flParticleDensity")?;
    let transform = b.transform("m_TransformInput")?;
    let count = b.bool("m_bUseCount")?;
    let local = b.bool("m_bUseLocalCoords")?;
    let add = b.bool("m_bOffsetExistingPos")?;
    Ok(Built::initializer(Epitrochoid { axes, radius, offset, density, transform, count, local, add }))
}

/// The place on the curve `t` of the way, from the two radii and the arm.
fn curve(axes: [Option<usize>; 2], t: f32, [big, small]: [f32; 2], arm: f32) -> Vec3 {
    let rolling = small + f32::EPSILON;
    let sum = big + rolling;
    let turned = (t / rolling) * sum;
    let mut out = [0.0; 3];
    if let Some(k) = axes[0] {
        out[k] = t.cos() * sum + turned.cos() * arm;
    }
    if let Some(k) = axes[1] {
        out[k] = t.sin() * sum + turned.sin() * arm;
    }
    out
}

impl Initializer for Epitrochoid {
    /// How many particles it has placed.
    type State = u32;

    fn access(&self) -> Access {
        Access { reads: Attribute::CREATION_TIME.set(), writes: Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set(), ..Access::default() }
    }

    /// The count goes on.
    fn restart(&self, _: &mut u32, _: &mut StepCx) {}

    fn run(&self, placed: &mut u32, cx: &mut StepCx, new: Range<usize>) {
        let [big, small, arm, density] = [&self.radius[0], &self.radius[1], &self.offset, &self.density].map(|v| v.reader(cx));
        let at = self.transform.at(&cx.points, &cx.time, cx.time.current);
        for i in new {
            let (radii, arm, density) = ([big.at(cx, i), small.at(cx, i)], arm.at(cx, i), density.at(cx, i));
            let t = if self.count {
                let t = *placed as f32 * density;
                *placed = placed.wrapping_add(1);
                t
            } else {
                density * cx.particles.float(Attribute::CREATION_TIME, i)
            };
            let mut out = curve(self.axes, t, radii, arm);
            if self.local {
                out = math::rotate(at.rotation, out);
            }
            for attribute in [Attribute::POSITION, Attribute::PREVIOUS_POSITION] {
                let base = if self.add { cx.particles.vector(attribute, i) } else { at.position };
                cx.particles.set_vector(attribute, i, math::add(base, out));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    // 1801285DE to 180128634: at 0 both circles point along the first axis.
    #[test]
    fn at_the_start_the_arm_adds_to_the_circle() {
        let p = curve([Some(0), Some(1)], 0.0, [3.0, 1.0], 2.0);
        assert!(near(p, [6.0, 0.0, 0.0]), "{p:?}");
    }

    // 1801285F0 and 1801285FD: the arm turns by t / r2 * (r1 + r2).
    #[test]
    fn the_arm_turns_faster_than_the_circle() {
        let t = std::f32::consts::FRAC_PI_2;
        // t * 4 is a whole turn.
        let p = curve([Some(0), Some(1)], t, [3.0, 1.0], 2.0);
        assert!(near(p, [2.0, 4.0, 0.0]), "{p:?}");
    }

    // 1801285D7, 18012863A: an axis of -1 takes no part; the second wins one both name.
    #[test]
    fn the_axes_are_chosen() {
        assert!(near(curve([None, Some(2)], 0.5, [1.0, 1.0], 0.0), [0.0, 0.0, 2.0 * 0.5_f32.sin()]));
        assert!(near(curve([Some(1), Some(1)], 0.0, [1.0, 1.0], 5.0), [0.0, 0.0, 0.0]));
    }

    #[test]
    fn a_rolling_circle_without_size_stays_a_number() {
        assert!(curve([Some(0), Some(1)], 0.0, [2.0, 0.0], 1.0).iter().all(|c| c.is_finite()));
    }
}
